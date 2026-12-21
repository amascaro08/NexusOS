//! Port of qt/src/streaming/VideoJitterBuffer.{h,cpp}
//!
//! RTP to H.264 access-unit reassembly with reordering. Ported from green-nx
//! (src/switch/stream/video_jitter.{hpp,cpp}), which in turn models green-vita.
//! A naive "assemble the current frame, drop it the instant the next timestamp
//! arrives" buffer drops any frame that lost a packet before the NACK
//! retransmit can arrive (~1 RTT), then feeds the decoder P-frames that
//! reference the dropped frame. This buffer instead:
//!   * holds incomplete frames for a short time so retransmits complete them,
//!   * asks again for a packet that is still missing, because on a lossy link
//!     the NACK or the retransmit is lost as easily as the original,
//!   * emits complete frames strictly in timestamp (decode) order,
//!   * on unrecoverable loss drops and refuses output until a fresh IDR.
//!
//! # RTP H.264 payload cases (RFC 6184)
//!
//! Each RTP payload is depacketized into Annex-B (4-byte start codes):
//!
//! | NAL type | Mode            | Handling                                                        |
//! |----------|-----------------|-----------------------------------------------------------------|
//! | 1..=23   | single NAL unit | `00 00 00 01` + the payload verbatim                            |
//! | 24       | STAP-A          | each `u16 size` + NALU becomes `00 00 00 01` + NALU; stops at a zero or truncated size |
//! | 28       | FU-A            | start fragment (S bit) emits start code + reconstructed NAL header `(indicator & 0xe0) \| (fu_header & 0x1f)`, then every fragment appends its bytes after the 2-byte FU header |
//! | other    | STAP-B, MTAP16/24, FU-B, reserved | ignored (xCloud never sends them)                |
//!
//! A frame is a set of packets sharing one RTP timestamp. It is complete when a
//! packet carries the marker bit, the packets are contiguous in sequence up to
//! the marker, and the lowest-seq packet is a partition head (single NALU,
//! STAP-A or an FU-A start fragment). Contiguity across frames is not required
//! because libwebrtc padding/probe packets sit between frames and consume
//! sequence numbers; [`crate::rtp::parse_rtp_packet`] strips their padding so
//! they arrive here with an empty payload and only feed the sequence tracker.
//!
//! Per-packet work allocates at most one payload buffer (recycled from a small
//! pool when a frame is released) and the access unit is written exactly once
//! into a reusable scratch buffer that is handed to `emit` as a slice.

use std::collections::VecDeque;

use crate::rtp::parse_rtp_packet;

/// A 1080p H.264 IDR keyframe is hundreds of KB.
const MAX_ACCESS_UNIT_BYTES: usize = 2 * 1024 * 1024;
/// Allow enough time for a NACK round trip on a distant xCloud route. The added
/// delay applies only while a frame is already incomplete.
const HOLD_MS: u64 = 200;
const MAX_FRAMES: usize = 32;
/// How long a packet may stay missing before it is asked for again. About one
/// round trip on a typical route; a retransmit already under way then merely
/// arrives twice.
const RENACK_INTERVAL_MS: u64 = 40;
/// Fast local recovery applies only below this round trip (ms).
const FAST_LOCAL_MAX_RTT_MS: f64 = 20.0;
/// Shortest repeat interval with fast local recovery (ms).
const FAST_LOCAL_MIN_RENACK_MS: u64 = 20;
/// NACKs sent for one packet at most, the first included.
const MAX_NACKS_PER_PACKET: u8 = 5;
/// Bound on the packets tracked as missing (a long outage is not chased).
const MAX_MISSING: usize = 512;
/// Upper bound on recycled payload buffers kept around between frames.
const MAX_SPARE_PAYLOADS: usize = 64;
/// No packet at all for longer than this is a pause in the link (Wi-Fi holding packets
/// back), not loss: the waiting frames' hold clocks stop for its length, so the packets
/// that arrive together after the pause can still complete them.
const SILENCE_MS: u64 = 60;
/// The most hold time a single pause gives back.
const MAX_SILENCE_CREDIT_MS: u64 = 600;
/// Only a stream in full flow pauses this way: at least this many packets in the
/// 100 to 200 ms before the silence (a 60 fps game stream sends about 1,000 a second).
const SILENCE_MIN_FLOW: u32 = 20;
const FLOW_WINDOW_MS: u64 = 100;
const START_CODE: [u8; 4] = [0x00, 0x00, 0x00, 0x01];

/// Fixed-point RFC 3550 estimator using the registered 90 kHz H.264 clock. An
/// observation gap/discontinuity resets the estimate rather than manufacturing a
/// network jitter spike. Padding does not enter this estimator.
#[derive(Default)]
struct ArrivalJitter {
    last: Option<(u64, u32)>,
    q4_ticks: u64,
}
impl ArrivalJitter {
    fn observe(&mut self, now_ms: u64, timestamp: u32) -> Option<u32> {
        let previous = self.last.replace((now_ms, timestamp));
        let (at, rtp) = previous?;
        let delta = i64::from(timestamp.wrapping_sub(rtp) as i32);
        if now_ms < at || now_ms - at > 2000 || delta.unsigned_abs() > 180_000 {
            self.q4_ticks = 0;
            return None;
        }
        let variation = ((now_ms - at) as i64 * 90 - delta).unsigned_abs();
        self.q4_ticks = self
            .q4_ticks
            .saturating_add(variation)
            .saturating_sub((self.q4_ticks + 8) >> 4);
        Some((self.q4_ticks.saturating_mul(1000) / (16 * 90)).min(u64::from(u32::MAX)) as u32)
    }
}

/// Counters for the HUD / health log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// RFC 3550 RTP interarrival variation, not jitter-buffer waiting or Wi-Fi proof.
    pub network_jitter_us: Option<u32>,
    pub packets: u32,
    pub frames: u32,
    pub dropped: u32,
    /// Link pauses after which the waiting frames were given their hold time back.
    pub silences_credited: u32,
    pub nacks: u32,
    /// Sequence numbers seen to be missing (before any retransmit).
    pub lost_packets: u32,
    pub resyncs: u32,
    pub last_frame_bytes: u32,
    /// Missing packets which subsequently arrived after a NACK, possibly reordered
    /// originals. This is not proof of a successful server retransmission.
    pub arrivals_after_nack: u32,
    pub after_nack_delay_sum_ms: u64,
    pub after_nack_delay_max_ms: u64,
}

/// Bounds for incomplete frames only; complete frames never acquire a fixed delay.
/// The legacy policy remains the default until the adaptive path is validated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecoveryWindow {
    pub hold_ms: u64,
    pub renack_ms: u64,
}
impl Default for RecoveryWindow {
    fn default() -> Self {
        Self {
            hold_ms: HOLD_MS,
            renack_ms: RENACK_INTERVAL_MS,
        }
    }
}

/// Bounded recovery-delay estimator. Observations include delayed original packets,
/// so neither the estimate nor its variance is labelled RTT/network jitter. Unknown
/// routes start conservatively. Eight samples precede the first change; reductions
/// then need 32 more samples and move at most 10 ms per observation window.
#[derive(Default)]
struct RecoveryEstimator {
    preference: RecoveryPreference,
    rtt_ms: Option<f64>,
    network_floor_ms: u64,
    enabled: bool,
    /// See [`VideoJitterBuffer::set_fast_local_recovery`].
    fast_local: bool,
    samples: u32,
    mean_ms: f64,
    deviation_ms: f64,
    window: RecoveryWindow,
}

#[derive(Debug, Default, Clone, Copy)]
pub enum RecoveryPreference {
    Responsiveness,
    #[default]
    Balanced,
    Smooth,
}
impl RecoveryEstimator {
    fn observe(&mut self, delay_ms: u64) {
        if !self.enabled {
            return;
        }
        self.samples = self.samples.saturating_add(1);
        let delay = delay_ms.min(240) as f64;
        if self.samples == 1 {
            self.mean_ms = delay;
        }
        let error = delay - self.mean_ms;
        self.mean_ms += error / 8.0;
        self.deviation_ms += (error.abs() - self.deviation_ms) / 8.0;
        if self.samples < 8 {
            return;
        }
        let target = (self.mean_ms * 2.0 + self.deviation_ms * 4.0 + 20.0)
            .ceil()
            .clamp(80.0, 240.0) as u64;
        if target > self.window.hold_ms {
            self.window.hold_ms = target;
        } else if self.samples.is_multiple_of(32) {
            self.window.hold_ms = self.window.hold_ms.saturating_sub(10).max(target);
        }
        // Never repeat more frequently than the existing 40 ms baseline. The
        // original per-packet five-request cap remains unchanged.
        self.window.renack_ms = (self.mean_ms.ceil() as u64).clamp(40, 80);
    }
}

/// What the caller must do after [`VideoJitterBuffer::receive`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReceiveOutcome {
    /// Set when the caller should send a keyframe request (PLI / FIR).
    pub want_keyframe: bool,
}

/// RFC 3550 receiver-report loss fields, from [`VideoJitterBuffer::report_stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReceiverReport {
    pub fraction_lost: u8,
    /// 24-bit cumulative number of packets lost.
    pub cumulative_lost: u32,
    /// Extended highest sequence number received (cycles + max seq).
    pub highest_seq_ext: u32,
}

struct Packet {
    seq: u16,
    marker: bool,
    payload: Vec<u8>,
}

/// A packet seen to be missing, until it arrives or is given up on.
struct Missing {
    seq: u16,
    since_ms: u64,
    last_nack_ms: u64,
    nacks: u8,
    window: RecoveryWindow,
}

/// Transport-clock observations for one emitted access unit. Completion means the
/// current received packet set became internally assemblable; it does not prove that
/// every sender packet arrived and is not sender/display time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AccessUnitTiming {
    pub rtp_timestamp: u32,
    pub first_packet_ms: u64,
    pub complete_ms: u64,
    pub emitted_ms: u64,
}
impl AccessUnitTiming {
    pub fn assembly_ms(self) -> u64 {
        self.complete_ms.saturating_sub(self.first_packet_ms)
    }
    pub fn ordered_wait_ms(self) -> u64 {
        self.emitted_ms.saturating_sub(self.complete_ms)
    }
    pub fn total_wait_ms(self) -> u64 {
        self.emitted_ms.saturating_sub(self.first_packet_ms)
    }
}

struct Frame {
    timestamp: u32,
    first_seen_ms: u64,
    complete_ms: Option<u64>,
    packets: Vec<Packet>,
    hold_ms: u64,
}

pub struct VideoJitterBuffer {
    arrival_jitter: ArrivalJitter,
    recovery: RecoveryEstimator,
    frames: VecDeque<Frame>,
    last_timestamp: Option<u32>,
    waiting_keyframe: bool,

    have_seq: bool,
    max_seq: u16,
    cycles: u32,
    base_seq: u32,
    received: u32,
    received_prior: u32,
    expected_prior: u32,

    stats: Stats,

    /// Packets NACKed and not yet received, for asking again.
    missing: Vec<Missing>,
    /// Scratch: the sequence numbers of one round of repeated NACKs.
    renack: Vec<u16>,

    /// Scratch: the access unit being assembled (reused across calls).
    access_unit: Vec<u8>,
    /// Scratch: packet indices sorted by sequence (reused across calls).
    ordered: Vec<usize>,
    /// Recycled payload buffers from released frames.
    spare_payloads: Vec<Vec<u8>>,
    /// When the last packet of any kind arrived.
    last_packet_ms: Option<u64>,
    /// Packets in the current and the previous [`FLOW_WINDOW_MS`] window.
    flow_start_ms: u64,
    flow_now: u32,
    flow_before: u32,
}

impl Default for VideoJitterBuffer {
    fn default() -> Self {
        Self {
            arrival_jitter: ArrivalJitter::default(),
            recovery: RecoveryEstimator::default(),
            frames: VecDeque::with_capacity(MAX_FRAMES),
            last_timestamp: None,
            waiting_keyframe: true,
            have_seq: false,
            max_seq: 0,
            cycles: 0,
            base_seq: 0,
            received: 0,
            received_prior: 0,
            expected_prior: 0,
            stats: Stats::default(),
            missing: Vec::new(),
            renack: Vec::new(),
            access_unit: Vec::new(),
            ordered: Vec::new(),
            spare_payloads: Vec::new(),
            last_packet_ms: None,
            flow_start_ms: 0,
            flow_now: 0,
            flow_before: 0,
        }
    }
}

#[inline]
fn timestamp_newer(a: u32, b: u32) -> bool {
    let delta = a.wrapping_sub(b);
    delta != 0 && delta < (1u32 << 31)
}

#[inline]
fn nal_type(p: &[u8]) -> u8 {
    p.first().map_or(0, |b| b & 0x1f)
}

fn is_partition_head(p: &[u8]) -> bool {
    let ty = nal_type(p);
    if ty == 28 {
        return p.len() > 1 && (p[1] & 0x80) != 0; // FU-A start
    }
    (1..=24).contains(&ty) // single NALU or STAP-A
}

/// Appends the NAL unit(s) carried by one RTP payload to `au` as Annex-B.
fn depacketize(p: &[u8], au: &mut Vec<u8>) {
    if p.is_empty() {
        return;
    }
    let ty = nal_type(p);
    if (1..=23).contains(&ty) {
        au.extend_from_slice(&START_CODE);
        au.extend_from_slice(p);
    } else if ty == 24 {
        // STAP-A
        let mut i = 1;
        while i + 2 <= p.len() {
            let n = usize::from(u16::from_be_bytes([p[i], p[i + 1]]));
            i += 2;
            if n == 0 || i + n > p.len() {
                break;
            }
            au.extend_from_slice(&START_CODE);
            au.extend_from_slice(&p[i..i + n]);
            i += n;
        }
    } else if ty == 28 {
        // FU-A
        if p.len() < 2 {
            return;
        }
        if p[1] & 0x80 != 0 {
            // start
            au.extend_from_slice(&START_CODE);
            au.push((p[0] & 0xe0) | (p[1] & 0x1f));
        }
        au.extend_from_slice(&p[2..]);
    }
}

fn has_keyframe(au: &[u8]) -> bool {
    // IDR slices only (NAL type 5). xCloud repeats SPS/PPS in-band without an
    // IDR, and accepting a bare SPS resumed decode on P-frames whose references
    // were never decoded, producing self-sustaining green/pixelated garbage.
    au.windows(5)
        .any(|w| w[0] == 0 && w[1] == 0 && w[2] == 0 && w[3] == 1 && (w[4] & 0x1f) == 5)
}

/// Order and check the observed packet set without copying/depacketizing payloads.
fn ordered_complete(frame: &Frame, ordered: &mut Vec<usize>) -> Option<u16> {
    let marker = frame.packets.iter().find(|p| p.marker)?.seq;

    ordered.clear();
    ordered.extend(0..frame.packets.len());
    // Ascending sequence relative to the marker (largest distance first).
    ordered.sort_unstable_by_key(|&i| std::cmp::Reverse(marker.wrapping_sub(frame.packets[i].seq)));

    // Emit as soon as the frame is internally complete: its lowest-seq packet
    // must be a NALU/partition head and the packets must be contiguous up to the
    // marker. Contiguity across frames is deliberately not required, because RTP
    // padding/probing packets sit between frames and consume sequence numbers.
    let first = &frame.packets[ordered[0]];
    if !is_partition_head(&first.payload) {
        return None;
    }
    for pair in ordered.windows(2) {
        if frame.packets[pair[1]].seq != frame.packets[pair[0]].seq.wrapping_add(1) {
            return None;
        }
    }

    Some(marker)
}

/// Assemble only internally complete frames; enforce the existing AU size limit.
fn try_assemble(frame: &Frame, access_unit: &mut Vec<u8>, ordered: &mut Vec<usize>) -> Option<u16> {
    let marker = ordered_complete(frame, ordered)?;
    access_unit.clear();
    for &i in ordered.iter() {
        depacketize(&frame.packets[i].payload, access_unit);
        if access_unit.len() > MAX_ACCESS_UNIT_BYTES {
            return None;
        }
    }
    Some(marker)
}

impl VideoJitterBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.arrival_jitter = ArrivalJitter::default();
        self.recovery = RecoveryEstimator {
            enabled: self.recovery.enabled,
            preference: self.recovery.preference,
            ..Default::default()
        };
        for frame in self.frames.drain(..) {
            // Keep the buffers; the stream restarts but the sizes stay similar.
            for packet in frame.packets {
                if self.spare_payloads.len() < MAX_SPARE_PAYLOADS {
                    let mut payload = packet.payload;
                    payload.clear();
                    self.spare_payloads.push(payload);
                }
            }
        }
        self.last_timestamp = None;
        self.waiting_keyframe = true;
        self.stats = Stats::default();
        self.missing.clear();
        self.have_seq = false;
        self.max_seq = 0;
        self.cycles = 0;
        self.base_seq = 0;
        self.received = 0;
        self.received_prior = 0;
        self.expected_prior = 0;
        self.last_packet_ms = None;
        self.flow_start_ms = 0;
        self.flow_now = 0;
        self.flow_before = 0;
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Applies to newly observed frames/missing packets. Existing deadlines are
    /// immutable so a preference or estimate change cannot truncate active recovery.
    pub fn set_adaptive_recovery(&mut self, enabled: bool) {
        if enabled != self.recovery.enabled {
            self.recovery = RecoveryEstimator {
                enabled,
                preference: self.recovery.preference,
                fast_local: self.recovery.fast_local,
                ..Default::default()
            };
        }
    }

    pub fn recovery_window(&self) -> RecoveryWindow {
        let mut window = self.recovery.window;
        if self.recovery.enabled
            && let Some(rtt) = self.recovery.rtt_ms
        {
            window.hold_ms = window.hold_ms.max(self.recovery.network_floor_ms);
            window.renack_ms = window.renack_ms.max(rtt.ceil().clamp(40.0, 80.0) as u64);
        }
        if self.recovery.enabled {
            let (min, max) = match self.recovery.preference {
                RecoveryPreference::Responsiveness => (40, 140),
                RecoveryPreference::Balanced => (80, 240),
                RecoveryPreference::Smooth => (120, 240),
            };
            window.hold_ms = window.hold_ms.clamp(min, max);
        }
        if let Some(renack) = self.fast_local_renack_ms() {
            window.renack_ms = window.renack_ms.min(renack);
        }
        window
    }

    /// NexusOS: on a measured round trip under [`FAST_LOCAL_MAX_RTT_MS`] (a home
    /// network), a missing packet is asked for again after about two round trips plus
    /// 10 ms, between 20 and 40 ms, instead of the 40 ms floor. The per-packet request
    /// cap and the hold time are unchanged, so it only makes repeat requests sooner.
    pub fn set_fast_local_recovery(&mut self, enabled: bool) {
        self.recovery.fast_local = enabled;
    }

    fn fast_local_renack_ms(&self) -> Option<u64> {
        let rtt = self.recovery.rtt_ms.filter(|_| self.recovery.fast_local)?;
        (rtt < FAST_LOCAL_MAX_RTT_MS).then(|| {
            (rtt * 2.0 + 10.0)
                .ceil()
                .clamp(FAST_LOCAL_MIN_RENACK_MS as f64, RENACK_INTERVAL_MS as f64)
                as u64
        })
    }
    pub fn set_recovery_preference(&mut self, preference: RecoveryPreference) {
        self.recovery.preference = preference;
    }

    pub fn set_network_conditions(&mut self, rtt_ms: Option<f64>, jitter_ms: Option<f64>) {
        self.recovery.rtt_ms = rtt_ms.filter(|v| v.is_finite() && *v > 0.0 && *v <= 60_000.0);
        let jitter = jitter_ms
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0)
            .min(1000.0);
        let target = self.recovery.rtt_ms.map_or(0, |rtt| {
            (rtt * 1.5 + jitter * 4.0 + 20.0).ceil().clamp(80.0, 240.0) as u64
        });
        self.recovery.network_floor_ms = if target > self.recovery.network_floor_ms {
            target
        } else {
            self.recovery
                .network_floor_ms
                .saturating_sub(10)
                .max(target)
        };
    }

    /// True while dropping everything until a real IDR arrives.
    pub fn waiting_keyframe(&self) -> bool {
        self.waiting_keyframe
    }

    /// Fills receiver-report loss statistics (RFC 3550 A.3). `None` when
    /// nothing was seen yet. Each call closes one report interval.
    pub fn report_stats(&mut self) -> Option<ReceiverReport> {
        if !self.have_seq {
            return None;
        }
        let extended_max = self.cycles.wrapping_add(u32::from(self.max_seq));
        let expected = extended_max.wrapping_sub(self.base_seq).wrapping_add(1);
        let lost = expected.saturating_sub(self.received);
        let expected_interval = expected.wrapping_sub(self.expected_prior);
        let received_interval = self.received.wrapping_sub(self.received_prior);
        self.expected_prior = expected;
        self.received_prior = self.received;
        let lost_interval = expected_interval.saturating_sub(received_interval);
        let fraction_lost = if expected_interval == 0 || lost_interval == 0 {
            0
        } else {
            ((lost_interval << 8) / expected_interval) as u8
        };
        Some(ReceiverReport {
            fraction_lost,
            cumulative_lost: lost & 0x00ff_ffff,
            highest_seq_ext: extended_max,
        })
    }

    /// Feeds one decrypted RTP packet at `now_ms` (monotonic milliseconds).
    ///
    /// `emit` receives every complete Annex-B access unit in timestamp order;
    /// `nack(pid, blp)` is called for each generic-NACK item to send. The
    /// returned outcome says whether a keyframe request is due.
    pub fn receive(
        &mut self,
        rtp: &[u8],
        now_ms: u64,
        mut emit: impl FnMut(&[u8]),
        nack: impl FnMut(u16, u16),
    ) -> ReceiveOutcome {
        self.receive_with_wait(rtp, now_ms, |au, _wait_ms| emit(au), nack)
    }

    /// [`VideoJitterBuffer::receive`] whose `emit` also gets the access unit's jitter
    /// wait: the milliseconds from the first RTP packet of the frame arriving
    /// (`Frame.first_seen_ms`) to the frame being emitted at `now_ms`. Zero when the frame
    /// completed with the packet that created it. The bytes emitted are identical to
    /// `receive`.
    pub fn receive_with_wait(
        &mut self,
        rtp: &[u8],
        now_ms: u64,
        mut emit: impl FnMut(&[u8], u64),
        nack: impl FnMut(u16, u16),
    ) -> ReceiveOutcome {
        self.receive_observed(
            rtp,
            now_ms,
            |au, timing| emit(au, timing.total_wait_ms()),
            nack,
        )
    }

    /// Like `receive`, with source timestamp and separate packet assembly/ordered
    /// release observations. A structural check behind the front frame records
    /// completion without copying/depacketizing a second access unit.
    pub fn receive_observed(
        &mut self,
        rtp: &[u8],
        now_ms: u64,
        mut emit: impl FnMut(&[u8], AccessUnitTiming),
        mut nack: impl FnMut(u16, u16),
    ) -> ReceiveOutcome {
        let mut outcome = ReceiveOutcome::default();
        let Ok(view) = parse_rtp_packet(rtp) else {
            return outcome;
        };
        self.stats.packets += 1;
        let flowing = self.flow_now + self.flow_before >= SILENCE_MIN_FLOW;
        if now_ms.saturating_sub(self.flow_start_ms) >= FLOW_WINDOW_MS {
            let elapsed = now_ms.saturating_sub(self.flow_start_ms);
            self.flow_before = if elapsed < 2 * FLOW_WINDOW_MS {
                self.flow_now
            } else {
                0
            };
            self.flow_now = 0;
            self.flow_start_ms = now_ms;
        }
        self.flow_now = self.flow_now.saturating_add(1);
        if let Some(last) = self.last_packet_ms.replace(now_ms) {
            let silence = now_ms.saturating_sub(last);
            if silence > SILENCE_MS && flowing {
                // An Ally log (Dec 21) dropped three frames 170 ms after a 456 ms Wi-Fi
                // pause began, as the first packets after it arrived, then waited for a
                // keyframe and threw away 26 more; nothing had been lost.
                let credit = silence.min(MAX_SILENCE_CREDIT_MS);
                for frame in &mut self.frames {
                    frame.first_seen_ms = frame.first_seen_ms.saturating_add(credit).min(now_ms);
                }
                for missing in &mut self.missing {
                    missing.since_ms = missing.since_ms.saturating_add(credit).min(now_ms);
                }
                self.stats.silences_credited = self.stats.silences_credited.saturating_add(1);
            }
        }
        if !view.payload.is_empty() {
            self.stats.network_jitter_us = self.arrival_jitter.observe(now_ms, view.timestamp);
        }

        // Global sequence tracking: NACK gaps and receiver-report statistics.
        if !self.have_seq {
            self.have_seq = true;
            self.base_seq = u32::from(view.sequence);
            self.max_seq = view.sequence;
            self.cycles = 0;
            self.received = 0;
        }
        self.received = self.received.wrapping_add(1);
        if let Some(index) = self.missing.iter().position(|m| m.seq == view.sequence) {
            let missing = self.missing.swap_remove(index);
            let delay = now_ms.saturating_sub(missing.since_ms);
            if delay <= missing.window.hold_ms {
                self.stats.arrivals_after_nack = self.stats.arrivals_after_nack.saturating_add(1);
                self.stats.after_nack_delay_sum_ms =
                    self.stats.after_nack_delay_sum_ms.saturating_add(delay);
                self.stats.after_nack_delay_max_ms = self.stats.after_nack_delay_max_ms.max(delay);
                self.recovery.observe(delay);
            }
        }
        let seq_delta = view.sequence.wrapping_sub(self.max_seq);
        if seq_delta != 0 && seq_delta < 0x8000 {
            if view.sequence < self.max_seq {
                self.cycles = self.cycles.wrapping_add(0x10000);
            }
            let gap = seq_delta - 1;
            self.stats.lost_packets += u32::from(gap);
            if gap > 0 && gap <= 255 {
                let mut pid = self.max_seq.wrapping_add(1);
                while pid != view.sequence {
                    let mut blp: u16 = 0;
                    let mut next = pid.wrapping_add(1);
                    let mut bit = 0;
                    while bit < 16 && next != view.sequence {
                        blp |= 1u16 << bit;
                        bit += 1;
                        next = next.wrapping_add(1);
                    }
                    nack(pid, blp);
                    self.stats.nacks += 1;
                    pid = next;
                }
                let mut seq = self.max_seq.wrapping_add(1);
                while seq != view.sequence && self.missing.len() < MAX_MISSING {
                    self.missing.push(Missing {
                        seq,
                        since_ms: now_ms,
                        last_nack_ms: now_ms,
                        nacks: 1,
                        window: self.recovery_window(),
                    });
                    seq = seq.wrapping_add(1);
                }
            }
            self.max_seq = view.sequence;
        }
        self.nack_again(now_ms, &mut nack);

        if view.payload.is_empty() {
            return outcome; // padding or empty packet: nothing to assemble
        }

        // A burst can fill the bounded queue before its oldest frame expires.
        // Reap it before refusing a *new* timestamp; otherwise every future frame
        // returns here forever and the normal drain below can never run.
        // An existing frame still gets its late fragment before we test its deadline.
        if self.frames.len() >= MAX_FRAMES
            && !self
                .frames
                .iter()
                .any(|frame| frame.timestamp == view.timestamp)
        {
            self.drain_frames(now_ms, &mut emit, &mut outcome);
            if self.frames.len() < MAX_FRAMES {
                tracing::info!(target: "Video", remaining_frames = self.frames.len(), "Expired full video jitter queue drained");
            }
        }
        let Some(index) = self.find_or_create(view.timestamp, now_ms) else {
            return outcome;
        };
        {
            let frame = &mut self.frames[index];
            if frame.packets.iter().any(|p| p.seq == view.sequence) {
                return outcome; // duplicate or retransmit
            }
            let mut payload = self.spare_payloads.pop().unwrap_or_default();
            payload.extend_from_slice(view.payload);
            frame.packets.push(Packet {
                seq: view.sequence,
                marker: view.marker,
                payload,
            });
        }

        // A complete later frame can wait behind an incomplete earlier one.
        // Only inspect the frame changed by this packet; reuse the ordering scratch
        // and never copy payloads or scan all queued frames for diagnostics.
        if index > 0 {
            let frame = &mut self.frames[index];
            if ordered_complete(frame, &mut self.ordered).is_some() {
                // New (non-duplicate) data changes the AU that will be emitted.
                // A late prefix can extend an already assemblable packet set.
                frame.complete_ms = Some(now_ms);
            } else {
                frame.complete_ms = None;
            }
        }

        self.drain_frames(now_ms, &mut emit, &mut outcome);
        outcome
    }

    fn drain_frames(
        &mut self,
        now_ms: u64,
        emit: &mut impl FnMut(&[u8], AccessUnitTiming),
        outcome: &mut ReceiveOutcome,
    ) {
        // Drain: emit complete frames in timestamp order, time out the rest.
        while let Some(front) = self.frames.front() {
            if try_assemble(front, &mut self.access_unit, &mut self.ordered).is_some() {
                let timing = AccessUnitTiming {
                    rtp_timestamp: front.timestamp,
                    first_packet_ms: front.first_seen_ms,
                    complete_ms: front.complete_ms.unwrap_or(now_ms),
                    emitted_ms: now_ms,
                };
                self.last_timestamp = Some(front.timestamp);
                self.recycle_front();
                if self.waiting_keyframe {
                    if !has_keyframe(&self.access_unit) {
                        outcome.want_keyframe = true;
                        self.stats.resyncs += 1;
                        continue;
                    }
                    self.waiting_keyframe = false;
                }
                self.stats.frames += 1;
                self.stats.last_frame_bytes = self.access_unit.len() as u32;
                emit(&self.access_unit, timing);
                continue;
            }
            if now_ms.saturating_sub(front.first_seen_ms) > front.hold_ms {
                tracing::debug!(
                    target: "Video",
                    timestamp = front.timestamp,
                    packets = front.packets.len(),
                    "dropping incomplete frame after hold; waiting for IDR"
                );
                self.last_timestamp = Some(front.timestamp);
                self.recycle_front();
                self.waiting_keyframe = true;
                outcome.want_keyframe = true;
                self.stats.dropped += 1;
                continue;
            }
            break;
        }
    }

    /// Repeats the NACK for every packet that has been missing for another
    /// [`RENACK_INTERVAL_MS`], and forgets the ones no longer worth asking for:
    /// a frame is only held [`HOLD_MS`], after which a keyframe is needed anyway.
    fn nack_again(&mut self, now_ms: u64, nack: &mut impl FnMut(u16, u16)) {
        if self.missing.is_empty() {
            return;
        }
        self.missing
            .retain(|m| now_ms.saturating_sub(m.since_ms) <= m.window.hold_ms);
        self.renack.clear();
        let backoff = self.recovery.enabled;
        for m in &mut self.missing {
            // Adaptive recovery spaces repeats out (interval, then twice it, ...): while
            // a burst of loss lasts, every repeat makes the sender resend again, and
            // copies of the same packet then crowd the link that is already struggling.
            let interval = if backoff {
                m.window
                    .renack_ms
                    .saturating_mul(1 << u32::from(m.nacks.saturating_sub(1)).min(4))
            } else {
                m.window.renack_ms
            };
            if m.nacks < MAX_NACKS_PER_PACKET && now_ms.saturating_sub(m.last_nack_ms) >= interval {
                m.last_nack_ms = now_ms;
                m.nacks += 1;
                self.renack.push(m.seq);
            }
        }
        if self.renack.is_empty() {
            return;
        }
        // Ascending sequence order: every missing packet is behind `max_seq`, so the
        // furthest behind comes first.
        let newest = self.max_seq;
        self.renack
            .sort_unstable_by_key(|&seq| std::cmp::Reverse(newest.wrapping_sub(seq)));
        let mut i = 0;
        while i < self.renack.len() {
            let pid = self.renack[i];
            let mut blp: u16 = 0;
            i += 1;
            while i < self.renack.len() {
                let offset = self.renack[i].wrapping_sub(pid);
                if offset == 0 || offset > 16 {
                    break;
                }
                blp |= 1u16 << (offset - 1);
                i += 1;
            }
            nack(pid, blp);
            self.stats.nacks += 1;
        }
    }

    /// Finds the frame with `timestamp` or inserts a new one in timestamp
    /// order. `None` when the timestamp is stale (already emitted/dropped past
    /// it) or the buffer is full.
    fn find_or_create(&mut self, timestamp: u32, now_ms: u64) -> Option<usize> {
        if let Some(i) = self.frames.iter().position(|f| f.timestamp == timestamp) {
            return Some(i);
        }
        if let Some(last) = self.last_timestamp
            && !timestamp_newer(timestamp, last)
        {
            return None;
        }
        if self.frames.len() >= MAX_FRAMES {
            return None;
        }

        let frame = Frame {
            timestamp,
            first_seen_ms: now_ms,
            complete_ms: None,
            packets: Vec::new(),
            hold_ms: self.recovery_window().hold_ms,
        };
        let mut index = 0;
        while index < self.frames.len() && timestamp_newer(timestamp, self.frames[index].timestamp)
        {
            index += 1;
        }
        self.frames.insert(index, frame);
        Some(index)
    }

    /// Pops the front frame and returns its payload buffers to the pool.
    fn recycle_front(&mut self) {
        if let Some(frame) = self.frames.pop_front() {
            for packet in frame.packets {
                if self.spare_payloads.len() < MAX_SPARE_PAYLOADS {
                    let mut payload = packet.payload;
                    payload.clear();
                    self.spare_payloads.push(payload);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rtp_packet(seq: u16, timestamp: u32, marker: bool, payload: &[u8]) -> Vec<u8> {
        let ssrc: u32 = 1;
        let mut packet = Vec::with_capacity(12 + payload.len());
        packet.push(0x80);
        packet.push((if marker { 0x80 } else { 0x00 }) | 96);
        packet.extend_from_slice(&seq.to_be_bytes());
        packet.extend_from_slice(&timestamp.to_be_bytes());
        packet.extend_from_slice(&ssrc.to_be_bytes());
        packet.extend_from_slice(payload);
        packet
    }

    fn no_nack(_: u16, _: u16) {}

    #[test]
    fn rfc_interarrival_jitter_uses_media_ticks_handles_wrap_and_resets_on_idle() {
        let mut jitter = ArrivalJitter::default();
        let base = u32::MAX - 100;
        assert_eq!(jitter.observe(0, base), None);
        assert_eq!(jitter.observe(16, base.wrapping_add(1440)), Some(0));
        assert_eq!(jitter.observe(36, base.wrapping_add(2880)), Some(250));
        assert_eq!(jitter.observe(3000, 100), None);
        assert_eq!(jitter.observe(3016, 1540), Some(0));
    }

    #[test]
    fn rtt_and_jitter_expand_only_future_adaptive_recovery_within_caps() {
        let mut buffer = VideoJitterBuffer::new();
        buffer.set_network_conditions(Some(150.0), Some(10.0));
        assert_eq!(
            buffer.recovery_window(),
            RecoveryWindow::default(),
            "legacy remains unchanged"
        );
        buffer.set_adaptive_recovery(true);
        buffer.receive(
            &rtp_packet(1, 0, false, &[0x7c, 0x85, 1]),
            0,
            |_| {},
            no_nack,
        );
        buffer.set_network_conditions(Some(150.0), Some(10.0));
        assert_eq!(
            buffer.recovery_window(),
            RecoveryWindow {
                hold_ms: 240,
                renack_ms: 80
            }
        );
        assert_eq!(buffer.frames[0].hold_ms, 200);
        buffer.set_network_conditions(None, None);
        assert_eq!(buffer.recovery_window().hold_ms, 200);
    }

    #[test]
    fn latency_preferences_bound_recovery_and_survive_session_reset() {
        let mut b = VideoJitterBuffer::new();
        b.set_adaptive_recovery(true);
        b.set_recovery_preference(RecoveryPreference::Responsiveness);
        b.set_network_conditions(Some(200.0), Some(20.0));
        assert_eq!(b.recovery_window().hold_ms, 140);
        b.reset();
        assert_eq!(b.recovery_window().hold_ms, 140);
        b.set_recovery_preference(RecoveryPreference::Smooth);
        for _ in 0..512 {
            b.recovery.observe(1);
        }
        assert_eq!(b.recovery_window().hold_ms, 120);
        b.set_adaptive_recovery(false);
        assert_eq!(b.recovery_window(), RecoveryWindow::default());
    }

    #[test]
    fn adaptive_recovery_is_opt_in_bounded_and_reduces_slowly() {
        let mut e = RecoveryEstimator::default();
        for _ in 0..100 {
            e.observe(1);
        }
        assert_eq!(e.window, RecoveryWindow::default());
        e.enabled = true;
        for _ in 0..31 {
            e.observe(10);
        }
        assert_eq!(e.window.hold_ms, 200);
        e.observe(10);
        assert_eq!(e.window.hold_ms, 190);
        for _ in 0..512 {
            e.observe(1);
        }
        assert_eq!(e.window.hold_ms, 80);
        for _ in 0..32 {
            e.observe(240);
        }
        assert_eq!(e.window.hold_ms, 240);
        assert!((40..=80).contains(&e.window.renack_ms));
    }

    #[test]
    fn recovery_updates_never_shorten_existing_frame_or_missing_packet_deadlines() {
        let mut b = VideoJitterBuffer::new();
        b.set_adaptive_recovery(true);
        b.receive(
            &rtp_packet(1, 0, false, &[0x7c, 0x85, 1]),
            0,
            |_| {},
            no_nack,
        );
        b.receive(
            &rtp_packet(3, 0, true, &[0x7c, 0x45, 3]),
            1,
            |_| {},
            no_nack,
        );
        for _ in 0..512 {
            b.recovery.observe(1);
        }
        assert_eq!(b.recovery_window().hold_ms, 80);
        assert_eq!(b.frames[0].hold_ms, 200);
        assert_eq!(b.missing[0].window.hold_ms, 200);
        let mut emitted = 0;
        b.receive(
            &rtp_packet(2, 0, false, &[0x7c, 0x05, 2]),
            150,
            |_| emitted += 1,
            no_nack,
        );
        assert_eq!(
            emitted, 1,
            "old recovery window must still admit the repair"
        );
        assert_eq!(b.stats().arrivals_after_nack, 1);
        assert_eq!(b.stats().after_nack_delay_max_ms, 149);
        let before = b.stats();
        b.receive(
            &rtp_packet(2, 0, false, &[0x7c, 0x05, 2]),
            151,
            |_| {},
            no_nack,
        );
        assert_eq!(b.stats().arrivals_after_nack, before.arrivals_after_nack);
        b.reset();
        assert_eq!(b.recovery_window(), RecoveryWindow::default());
        assert!(b.recovery.enabled);
        assert_eq!(b.stats().arrivals_after_nack, 0);
    }

    #[test]
    fn adaptive_loss_retains_idr_gate_and_nack_caps_through_timestamp_wrap() {
        let mut b = VideoJitterBuffer::new();
        b.set_adaptive_recovery(true);
        for _ in 0..512 {
            b.recovery.observe(1);
        }
        let mut emitted = Vec::new();
        b.receive(
            &rtp_packet(1, u32::MAX - 3000, true, &[0x65, 1]),
            0,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        b.receive(
            &rtp_packet(2, u32::MAX - 1500, false, &[0x7c, 0x81, 2]),
            1,
            |_| {},
            no_nack,
        );
        b.receive(
            &rtp_packet(4, u32::MAX - 1500, true, &[0x7c, 0x41, 4]),
            2,
            |_| {},
            no_nack,
        );
        // At the exact bound an incomplete reference is still recoverable.
        b.receive(
            &rtp_packet(5, 0, true, &[0x61, 5]),
            81,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert_eq!(emitted.len(), 1);
        let outcome = b.receive(
            &rtp_packet(6, 1500, true, &[0x61, 6]),
            82,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert!(outcome.want_keyframe);
        assert!(b.waiting_keyframe());
        assert_eq!(
            emitted.len(),
            1,
            "dependent compressed frames must be gated"
        );
        b.receive(
            &rtp_packet(7, 3000, true, &[0x65, 7]),
            83,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert_eq!(emitted.len(), 2);
        assert!(!b.waiting_keyframe());
        assert!(b.missing.iter().all(|m| m.nacks <= MAX_NACKS_PER_PACKET));
    }

    #[test]
    fn a_full_burst_of_incomplete_frames_cannot_permanently_block_new_video() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted = Vec::new();
        // A lossy mobile burst delivers many distinct partial frames within one hold
        // interval. Their missing fragments never arrive.
        for index in 0..MAX_FRAMES {
            buffer.receive(
                &rtp_packet(
                    index as u16,
                    1000 + index as u32 * 3000,
                    false,
                    &[0x7c, 0x85, 1],
                ),
                index as u64,
                |au| emitted.push(au.to_vec()),
                no_nack,
            );
        }
        assert_eq!(buffer.frames.len(), MAX_FRAMES);
        assert!(emitted.is_empty());
        // Once the hold expires, a fresh complete IDR must recover on the same peer.
        // The silence runs past the most hold time a pause gives back.
        buffer.receive(
            &rtp_packet(
                MAX_FRAMES as u16,
                1000 + MAX_FRAMES as u32 * 3000,
                true,
                &[0x65, 9],
            ),
            MAX_SILENCE_CREDIT_MS + HOLD_MS + MAX_FRAMES as u64 + 1,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert_eq!(emitted, vec![vec![0, 0, 0, 1, 0x65, 9]]);
        assert!(buffer.frames.is_empty());
        assert!(!buffer.waiting_keyframe());
        assert_eq!(buffer.stats().dropped, MAX_FRAMES as u32);
    }

    #[test]
    fn a_late_fragment_can_still_complete_an_existing_frame_in_a_full_queue() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted = Vec::new();
        for index in 0..MAX_FRAMES {
            buffer.receive(
                &rtp_packet(
                    (index * 2) as u16,
                    1000 + index as u32 * 3000,
                    false,
                    &[0x7c, 0x85, 1],
                ),
                index as u64,
                |au| emitted.push(au.to_vec()),
                no_nack,
            );
        }
        // The silence runs past the most hold time a pause gives back.
        buffer.receive(
            &rtp_packet(1, 1000, true, &[0x7c, 0x45, 2]),
            MAX_SILENCE_CREDIT_MS + HOLD_MS + MAX_FRAMES as u64 + 1,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert_eq!(emitted, vec![vec![0, 0, 0, 1, 0x65, 1, 2]]);
        assert_eq!(buffer.stats().dropped, (MAX_FRAMES - 1) as u32);
        assert!(buffer.frames.is_empty());
    }

    #[test]
    fn emits_complete_idr_frame() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted: Vec<Vec<u8>> = Vec::new();
        // Single NALU IDR (type 5), marker set.
        let outcome = buffer.receive(
            &rtp_packet(1, 1000, true, &[0x65, 0x01, 0x02]),
            0,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );

        assert_eq!(emitted.len(), 1);
        assert!(!outcome.want_keyframe);
        // Access unit starts with a 4-byte Annex-B start code then the IDR NAL.
        assert_eq!(emitted[0].len(), 7);
        assert_eq!(emitted[0][0], 0);
        assert_eq!(emitted[0][3], 1);
        assert_eq!(emitted[0][4] & 0x1f, 5);
        assert_eq!(buffer.stats().frames, 1);
    }

    #[test]
    fn gates_on_idr_until_keyframe() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted = 0;
        // Non-IDR single NALU (type 1): must be dropped while waiting for an IDR.
        let outcome = buffer.receive(
            &rtp_packet(1, 1000, true, &[0x41, 0x01]),
            0,
            |_| emitted += 1,
            no_nack,
        );
        assert_eq!(emitted, 0);
        assert!(outcome.want_keyframe);
        assert!(buffer.waiting_keyframe());
        assert!(buffer.stats().resyncs >= 1);

        // A real IDR then releases output.
        buffer.receive(
            &rtp_packet(2, 2000, true, &[0x65, 0x01]),
            10,
            |_| emitted += 1,
            no_nack,
        );
        assert_eq!(emitted, 1);
        assert!(!buffer.waiting_keyframe());
    }

    #[test]
    fn reassembles_fu_a() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted: Vec<Vec<u8>> = Vec::new();

        // FU-A fragmentation of an IDR: indicator 0x7c (F=0,NRI=3,type=28), 0x85 start.
        buffer.receive(
            &rtp_packet(1, 1000, false, &[0x7c, 0x85, 0xaa]),
            0,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        buffer.receive(
            &rtp_packet(2, 1000, false, &[0x7c, 0x05, 0xbb]),
            5,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert_eq!(emitted.len(), 0); // no marker yet

        buffer.receive(
            &rtp_packet(3, 1000, true, &[0x7c, 0x45, 0xcc]),
            10,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert_eq!(emitted.len(), 1);
        // start code + reconstructed IDR header + one payload byte per fragment.
        let au = &emitted[0];
        assert_eq!(au.len(), 4 + 1 + 1 + 1 + 1);
        assert_eq!(au[4] & 0x1f, 5);
        assert_eq!(&au[5..], &[0xaa, 0xbb, 0xcc]);
    }

    #[test]
    fn emits_in_timestamp_order() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted: Vec<Vec<u8>> = Vec::new();
        // Newer IDR (ts 2000) is emitted; the older frame (ts 1000) that arrives
        // afterwards is rejected as stale, so output never goes backwards.
        buffer.receive(
            &rtp_packet(1, 2000, true, &[0x65, 0xAA]),
            0,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        buffer.receive(
            &rtp_packet(2, 1000, true, &[0x65, 0xBB]),
            1,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0][5], 0xAA);
    }

    #[test]
    fn generates_nack_for_gap() {
        let mut buffer = VideoJitterBuffer::new();
        let mut nacks: Vec<(u16, u16)> = Vec::new();
        // Seq 1 arrives, then seq 4 -> 2 and 3 are missing.
        buffer.receive(
            &rtp_packet(1, 1000, false, &[0x65, 0x01]),
            0,
            |_| {},
            |pid, blp| nacks.push((pid, blp)),
        );
        buffer.receive(
            &rtp_packet(4, 1000, true, &[0x65, 0x04]),
            5,
            |_| {},
            |pid, blp| nacks.push((pid, blp)),
        );
        assert_eq!(nacks.len(), 1);
        assert_eq!(nacks[0].0, 2);
        // Bit 0 covers seq 3.
        assert_eq!(nacks[0].1 & 0x0001, 1);
        assert!(buffer.stats().nacks >= 1);
    }

    #[test]
    fn drops_incomplete_frame_after_hold() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted = 0;
        // IDR frame that is missing its marker packet: never complete.
        let first = buffer.receive(
            &rtp_packet(1, 1000, false, &[0x65, 0x01]),
            0,
            |_| emitted += 1,
            no_nack,
        );
        // Packets keep arriving (the link is alive) but the frame never completes:
        // after the hold window it is dropped and a keyframe is requested again.
        let mut want = first.want_keyframe;
        for i in 1..=25u16 {
            let outcome = buffer.receive(
                &rtp_packet(4 + i, 1000 + u32::from(i) * 1500, false, &[0x41, 0x02]),
                u64::from(i) * 20,
                |_| emitted += 1,
                no_nack,
            );
            want |= outcome.want_keyframe;
        }
        assert!(buffer.stats().dropped >= 1);
        assert!(want);
    }

    #[test]
    fn a_wifi_pause_does_not_use_up_the_hold_time() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted: Vec<Vec<u8>> = Vec::new();
        // A stream in full flow: a keyframe, then small frames, 30 packets in 100 ms.
        buffer.receive(
            &rtp_packet(1, 0, true, &[0x65, 0x01]),
            0,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        for i in 1..30u16 {
            buffer.receive(
                &rtp_packet(1 + i, u32::from(i) * 300, true, &[0x41, 0x01]),
                u64::from(i) * 3,
                |au| emitted.push(au.to_vec()),
                no_nack,
            );
        }
        let before = emitted.len();
        // The start of the next frame arrives, then the link goes silent for 450 ms.
        buffer.receive(
            &rtp_packet(31, 30_000, false, &[0x7c, 0x81, 0xaa]),
            90,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        // The rest arrives in the burst after the pause: the frame still completes.
        buffer.receive(
            &rtp_packet(32, 30_000, true, &[0x7c, 0x41, 0xbb]),
            540,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert_eq!(emitted.len(), before + 1, "{:?}", buffer.stats());
        assert_eq!(buffer.stats().dropped, 0);
        assert_eq!(buffer.stats().silences_credited, 1);
    }

    // --- Additional coverage beyond tst_videojitter.cpp ---

    #[test]
    fn retransmit_completes_held_frame() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted: Vec<Vec<u8>> = Vec::new();
        let mut nacks: Vec<(u16, u16)> = Vec::new();
        // FU-A IDR: start, (lost middle), end with marker.
        buffer.receive(
            &rtp_packet(1, 1000, false, &[0x7c, 0x85, 0xaa]),
            0,
            |au| emitted.push(au.to_vec()),
            |p, b| nacks.push((p, b)),
        );
        buffer.receive(
            &rtp_packet(3, 1000, true, &[0x7c, 0x45, 0xcc]),
            10,
            |au| emitted.push(au.to_vec()),
            |p, b| nacks.push((p, b)),
        );
        assert_eq!(nacks, vec![(2, 0)]);
        assert!(emitted.is_empty());
        // Retransmit arrives within the hold window and completes the frame.
        let outcome = buffer.receive(
            &rtp_packet(2, 1000, false, &[0x7c, 0x05, 0xbb]),
            60,
            |au| emitted.push(au.to_vec()),
            |p, b| nacks.push((p, b)),
        );
        assert!(!outcome.want_keyframe);
        assert_eq!(emitted.len(), 1);
        assert_eq!(&emitted[0][5..], &[0xaa, 0xbb, 0xcc]);
        assert_eq!(buffer.stats().dropped, 0);
    }

    #[test]
    fn stap_a_splits_aggregated_nalus() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted: Vec<Vec<u8>> = Vec::new();
        // STAP-A carrying SPS (type 7, 2 bytes), PPS (type 8, 1 byte), IDR (type 5, 2 bytes).
        let payload = [
            0x78, 0x00, 0x02, 0x67, 0x42, 0x00, 0x01, 0x68, 0x00, 0x02, 0x65, 0x88,
        ];
        buffer.receive(
            &rtp_packet(1, 1000, true, &payload),
            0,
            |au| emitted.push(au.to_vec()),
            no_nack,
        );
        assert_eq!(emitted.len(), 1);
        assert_eq!(
            emitted[0],
            vec![
                0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x68, 0, 0, 0, 1, 0x65, 0x88
            ]
        );
    }

    #[test]
    fn padding_only_packets_feed_sequence_tracking_without_a_frame() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted = 0;
        let mut nacks = 0;
        buffer.receive(
            &rtp_packet(1, 1000, true, &[0x65, 0x01]),
            0,
            |_| emitted += 1,
            |_, _| nacks += 1,
        );
        // Pure padding probe packet (P bit set, payload is all padding).
        let mut probe = rtp_packet(2, 1000, false, &[0, 0, 0, 4]);
        probe[0] |= 0x20;
        buffer.receive(&probe, 1, |_| emitted += 1, |_, _| nacks += 1);
        // Next frame is contiguous with the probe: no NACK, emitted normally.
        buffer.receive(
            &rtp_packet(3, 2000, true, &[0x41, 0x01]),
            17,
            |_| emitted += 1,
            |_, _| nacks += 1,
        );
        assert_eq!(emitted, 2);
        assert_eq!(nacks, 0);
        assert_eq!(buffer.stats().packets, 3);
        let report = buffer.report_stats().unwrap();
        assert_eq!(report.highest_seq_ext, 3);
        assert_eq!(report.cumulative_lost, 0);
        assert_eq!(report.fraction_lost, 0);
    }

    #[test]
    fn report_stats_counts_loss_and_cycles() {
        let mut buffer = VideoJitterBuffer::new();
        assert!(buffer.report_stats().is_none());
        buffer.receive(
            &rtp_packet(0xfffe, 1000, true, &[0x65, 0x01]),
            0,
            |_| {},
            no_nack,
        );
        // 0xffff lost; 0 and 1 arrive after the wrap.
        buffer.receive(
            &rtp_packet(0, 2000, true, &[0x41, 0x01]),
            16,
            |_| {},
            no_nack,
        );
        buffer.receive(
            &rtp_packet(1, 3000, true, &[0x41, 0x01]),
            33,
            |_| {},
            no_nack,
        );
        let report = buffer.report_stats().unwrap();
        assert_eq!(report.highest_seq_ext, 0x10001);
        assert_eq!(report.cumulative_lost, 1);
        // 4 expected, 3 received: 1/4 * 256 = 64.
        assert_eq!(report.fraction_lost, 64);
        // Second interval with no loss reports zero fraction, same cumulative.
        buffer.receive(
            &rtp_packet(2, 4000, true, &[0x41, 0x01]),
            50,
            |_| {},
            no_nack,
        );
        let report = buffer.report_stats().unwrap();
        assert_eq!(report.fraction_lost, 0);
        assert_eq!(report.cumulative_lost, 1);
        assert_eq!(report.highest_seq_ext, 0x10002);
    }

    /// Feeds an empty-payload packet (a padding probe): it advances the sequence
    /// tracking and the clock without touching any frame.
    fn tick(buffer: &mut VideoJitterBuffer, seq: u16, now_ms: u64) -> Vec<(u16, u16)> {
        let mut nacks = Vec::new();
        buffer.receive(
            &rtp_packet(seq, 9000, false, &[]),
            now_ms,
            |_| {},
            |p, b| nacks.push((p, b)),
        );
        nacks
    }

    #[test]
    fn a_packet_still_missing_is_asked_for_again() {
        let mut buffer = VideoJitterBuffer::new();
        assert!(tick(&mut buffer, 1, 0).is_empty());
        // 2 and 3 are lost.
        assert_eq!(tick(&mut buffer, 4, 0), vec![(2, 0x0001)]);
        // Nothing is repeated before the interval has passed.
        assert!(tick(&mut buffer, 5, 30).is_empty());
        assert_eq!(tick(&mut buffer, 6, RENACK_INTERVAL_MS), vec![(2, 0x0001)]);
        // The retransmit of 3 arrives; only 2 is repeated from now on.
        assert!(tick(&mut buffer, 3, 50).is_empty());
        assert_eq!(tick(&mut buffer, 7, 2 * RENACK_INTERVAL_MS), vec![(2, 0)]);
        // Once 2 arrives too there is nothing left to ask for.
        assert!(tick(&mut buffer, 2, 90).is_empty());
        assert!(tick(&mut buffer, 8, 3 * RENACK_INTERVAL_MS).is_empty());
    }

    #[test]
    fn packets_missing_from_separate_gaps_share_a_repeated_nack() {
        let mut buffer = VideoJitterBuffer::new();
        tick(&mut buffer, 1, 0);
        assert_eq!(tick(&mut buffer, 3, 0), vec![(2, 0)]);
        tick(&mut buffer, 4, 0);
        assert_eq!(tick(&mut buffer, 6, 0), vec![(5, 0)]);
        // Both are due together: one item, 5 being three after 2.
        assert_eq!(tick(&mut buffer, 7, RENACK_INTERVAL_MS), vec![(2, 0x0004)]);
    }

    #[test]
    fn asking_again_stops_after_the_hold_time_and_the_retry_limit() {
        let mut buffer = VideoJitterBuffer::new();
        tick(&mut buffer, 1, 0);
        assert_eq!(tick(&mut buffer, 3, 0), vec![(2, 0)]);
        // One packet every 10 ms for a second.
        let repeats: usize = (4..)
            .zip((10..1000).step_by(10))
            .map(|(seq, now_ms)| tick(&mut buffer, seq, now_ms).len())
            .sum();
        // Repeats at 40, 80, 120 and 160 ms; the frame hold ends at 200 ms and the
        // limit is five NACKs in all.
        assert_eq!(repeats, usize::from(MAX_NACKS_PER_PACKET) - 1);
        assert_eq!(buffer.stats().nacks, u32::from(MAX_NACKS_PER_PACKET));
    }

    #[test]
    fn adaptive_recovery_spaces_repeated_nacks_out() {
        let mut buffer = VideoJitterBuffer::new();
        buffer.set_adaptive_recovery(true);
        tick(&mut buffer, 1, 0);
        assert_eq!(tick(&mut buffer, 3, 0), vec![(2, 0)]);
        let renack = buffer.recovery_window().renack_ms;
        let mut repeats = Vec::new();
        for (seq, now_ms) in (4..).zip((5..1000).step_by(5)) {
            if !tick(&mut buffer, seq, now_ms).is_empty() {
                repeats.push(now_ms);
            }
        }
        // First repeat after one interval, the next after two more.
        assert!(!repeats.is_empty());
        assert!(repeats[0] >= renack && repeats[0] < renack + 5);
        for pair in repeats.windows(2) {
            assert!(pair[1] - pair[0] >= 2 * renack, "{repeats:?}");
        }
        // Fewer copies than the fixed-interval policy asks for.
        assert!(repeats.len() < usize::from(MAX_NACKS_PER_PACKET) - 1);
    }

    #[test]
    fn repeated_nacks_are_ordered_across_the_sequence_wrap() {
        let mut buffer = VideoJitterBuffer::new();
        tick(&mut buffer, 0xfffd, 0);
        // 0xfffe, 0xffff and 0 are lost.
        assert_eq!(tick(&mut buffer, 1, 0), vec![(0xfffe, 0x0003)]);
        assert_eq!(
            tick(&mut buffer, 2, RENACK_INTERVAL_MS),
            vec![(0xfffe, 0x0003)]
        );
    }

    #[test]
    fn nack_covers_long_gaps_with_multiple_items() {
        let mut buffer = VideoJitterBuffer::new();
        let mut nacks: Vec<(u16, u16)> = Vec::new();
        buffer.receive(
            &rtp_packet(10, 1000, true, &[0x65, 0x01]),
            0,
            |_| {},
            |p, b| nacks.push((p, b)),
        );
        // 11..=30 missing (20 packets): one full item (pid 11 + 16 bits) + one with 2 bits.
        buffer.receive(
            &rtp_packet(31, 2000, true, &[0x41, 0x01]),
            5,
            |_| {},
            |p, b| nacks.push((p, b)),
        );
        assert_eq!(nacks, vec![(11, 0xffff), (28, 0x0003)]);
        assert_eq!(buffer.stats().nacks, 2);
        // Gaps above 255 packets are treated as a stream jump: no NACK burst.
        nacks.clear();
        buffer.receive(
            &rtp_packet(1000, 3000, true, &[0x41, 0x01]),
            10,
            |_| {},
            |p, b| nacks.push((p, b)),
        );
        assert!(nacks.is_empty());
    }

    #[test]
    fn reset_clears_state() {
        let mut buffer = VideoJitterBuffer::new();
        buffer.receive(
            &rtp_packet(1, 1000, true, &[0x65, 0x01]),
            0,
            |_| {},
            no_nack,
        );
        buffer.receive(
            &rtp_packet(2, 2000, false, &[0x41, 0x01]),
            16,
            |_| {},
            no_nack,
        );
        assert!(!buffer.waiting_keyframe());
        buffer.reset();
        assert!(buffer.waiting_keyframe());
        assert_eq!(buffer.stats(), Stats::default());
        assert!(buffer.report_stats().is_none());
        // An older timestamp is accepted again after reset.
        let mut emitted = 0;
        buffer.receive(
            &rtp_packet(7, 500, true, &[0x65, 0x01]),
            20,
            |_| emitted += 1,
            no_nack,
        );
        assert_eq!(emitted, 1);
    }

    #[test]
    fn observations_separate_assembly_from_waiting_behind_an_older_frame() {
        let mut observed = VideoJitterBuffer::new();
        let mut legacy = VideoJitterBuffer::new();
        let packets = [
            (rtp_packet(1, 1000, true, &[0x65, 1]), 0),
            (rtp_packet(2, 2000, false, &[0x5c, 0x81, 0xaa]), 10),
            (rtp_packet(4, 3000, true, &[0x41, 2]), 20),
            (rtp_packet(4, 3000, true, &[0x41, 2]), 25), // duplicate cannot change completion
            (rtp_packet(3, 2000, true, &[0x5c, 0x41, 0xbb]), 50),
        ];
        let (mut actual, mut expected, mut timings) = (Vec::new(), Vec::new(), Vec::new());
        let (mut actual_nacks, mut expected_nacks) = (Vec::new(), Vec::new());
        for (packet, time) in packets {
            let a = observed.receive_observed(
                &packet,
                time,
                |au, timing| {
                    actual.push(au.to_vec());
                    timings.push(timing);
                },
                |pid, blp| actual_nacks.push((pid, blp)),
            );
            let b = legacy.receive(
                &packet,
                time,
                |au| expected.push(au.to_vec()),
                |pid, blp| expected_nacks.push((pid, blp)),
            );
            assert_eq!(a, b);
        }
        assert_eq!(actual, expected);
        assert_eq!(actual_nacks, expected_nacks);
        assert_eq!(observed.stats(), legacy.stats());
        assert_eq!(
            timings.iter().map(|t| t.rtp_timestamp).collect::<Vec<_>>(),
            [1000, 2000, 3000]
        );
        assert_eq!(
            (timings[1].assembly_ms(), timings[1].ordered_wait_ms()),
            (40, 0)
        );
        assert_eq!(
            (timings[2].assembly_ms(), timings[2].ordered_wait_ms()),
            (0, 30)
        );
        assert_eq!(timings[2].complete_ms, 20);
    }

    #[test]
    fn a_late_prefix_updates_completion_for_the_packet_set_actually_emitted() {
        let mut buffer = VideoJitterBuffer::new();
        let mut timings = Vec::new();
        let mut aus = Vec::new();
        for (packet, time) in [
            (rtp_packet(1, 1000, true, &[0x65, 1]), 0),
            (rtp_packet(2, 2000, false, &[0x5c, 0x81, 2]), 10),
            (rtp_packet(5, 3000, true, &[0x41, 5]), 20),
            (rtp_packet(4, 3000, false, &[0x41, 4]), 30),
            (rtp_packet(3, 2000, true, &[0x5c, 0x41, 3]), 50),
        ] {
            buffer.receive_observed(
                &packet,
                time,
                |au, timing| {
                    aus.push(au.to_vec());
                    timings.push(timing);
                },
                no_nack,
            );
        }
        assert_eq!(timings[2].rtp_timestamp, 3000);
        assert_eq!(
            (
                timings[2].first_packet_ms,
                timings[2].complete_ms,
                timings[2].emitted_ms
            ),
            (20, 30, 50)
        );
        assert_eq!(
            (timings[2].assembly_ms(), timings[2].ordered_wait_ms()),
            (10, 20)
        );
        assert_eq!(aus[2], [0, 0, 0, 1, 0x41, 4, 0, 0, 0, 1, 0x41, 5]);
    }

    #[test]
    fn ordered_observation_preserves_existing_timeout_and_idr_recovery() {
        let mut buffer = VideoJitterBuffer::new();
        let mut timings = Vec::new();
        for (packet, time) in [
            (rtp_packet(1, 1000, true, &[0x65, 1]), 0),
            (rtp_packet(2, 2000, false, &[0x5c, 0x81, 2]), 10),
            (rtp_packet(4, 3000, true, &[0x65, 3]), 20),
            (rtp_packet(5, 4000, true, &[0x41, 4]), HOLD_MS + 11),
        ] {
            buffer.receive_observed(&packet, time, |_, timing| timings.push(timing), no_nack);
        }
        assert_eq!(buffer.stats().dropped, 1);
        assert_eq!(
            timings.iter().map(|t| t.rtp_timestamp).collect::<Vec<_>>(),
            [1000, 3000, 4000]
        );
        assert_eq!(timings[1].complete_ms, 20);
        assert_eq!(timings[1].ordered_wait_ms(), HOLD_MS + 11 - 20);
        assert!(!buffer.waiting_keyframe());
    }

    #[test]
    fn observation_identity_survives_rtp_and_sequence_wrap_and_late_recovery() {
        let mut buffer = VideoJitterBuffer::new();
        let mut timings = Vec::new();
        for (packet, time) in [
            (rtp_packet(65534, u32::MAX - 6000, true, &[0x65, 1]), 0),
            (
                rtp_packet(65535, u32::MAX - 3000, false, &[0x5c, 0x81, 2]),
                10,
            ),
            (rtp_packet(1, 1000, true, &[0x41, 3]), 20),
            (rtp_packet(0, u32::MAX - 3000, true, &[0x5c, 0x41, 4]), 40),
        ] {
            buffer.receive_observed(&packet, time, |_, timing| timings.push(timing), no_nack);
        }
        assert_eq!(timings.len(), 3);
        assert_eq!(timings[1].rtp_timestamp, u32::MAX - 3000);
        assert_eq!(timings[2].rtp_timestamp, 1000);
        assert_eq!(
            (timings[1].assembly_ms(), timings[2].ordered_wait_ms()),
            (30, 20)
        );
        buffer.reset();
        timings.clear();
        buffer.receive_observed(
            &rtp_packet(1, 1000, true, &[0x65, 1]),
            100,
            |_, t| timings.push(t),
            no_nack,
        );
        assert_eq!(timings[0].first_packet_ms, 100);
        assert_eq!(timings[0].total_wait_ms(), 0);
    }

    #[test]
    fn receive_with_wait_reports_the_hold_since_the_first_packet() {
        let mut buffer = VideoJitterBuffer::new();
        let mut emitted: Vec<(Vec<u8>, u64)> = Vec::new();
        // Single-packet IDR: complete on arrival, no wait.
        buffer.receive_with_wait(
            &rtp_packet(1, 1000, true, &[0x65, 0x01]),
            100,
            |au, wait| emitted.push((au.to_vec(), wait)),
            no_nack,
        );
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].1, 0);
        // FU-A P-frame whose first fragment arrives at 110 and the marker at 123.
        buffer.receive_with_wait(
            &rtp_packet(2, 2000, false, &[0x5c, 0x81, 0xaa]),
            110,
            |au, wait| emitted.push((au.to_vec(), wait)),
            no_nack,
        );
        buffer.receive_with_wait(
            &rtp_packet(3, 2000, true, &[0x5c, 0x41, 0xbb]),
            123,
            |au, wait| emitted.push((au.to_vec(), wait)),
            no_nack,
        );
        assert_eq!(emitted.len(), 2);
        assert_eq!(emitted[1].1, 13);
        // Same bytes as `receive` would have produced.
        assert_eq!(emitted[1].0, vec![0, 0, 0, 1, 0x41, 0xaa, 0xbb]);
    }

    #[test]
    fn fast_local_recovery_repeats_sooner_only_on_short_round_trips() {
        let mut b = VideoJitterBuffer::new();
        b.set_network_conditions(Some(5.0), Some(1.0));
        assert_eq!(
            b.recovery_window().renack_ms,
            RENACK_INTERVAL_MS,
            "off by default"
        );
        b.set_fast_local_recovery(true);
        assert_eq!(b.recovery_window().renack_ms, 20);
        assert_eq!(b.recovery_window().hold_ms, HOLD_MS, "hold time unchanged");
        b.set_network_conditions(Some(12.0), Some(1.0));
        assert_eq!(b.recovery_window().renack_ms, 34);
        b.set_network_conditions(Some(25.0), Some(1.0));
        assert_eq!(
            b.recovery_window().renack_ms,
            RENACK_INTERVAL_MS,
            "not on longer routes"
        );
        b.set_network_conditions(None, None);
        assert_eq!(b.recovery_window().renack_ms, RENACK_INTERVAL_MS);
        // Survives switching the adaptive estimator on.
        b.set_adaptive_recovery(true);
        b.set_network_conditions(Some(5.0), Some(1.0));
        assert_eq!(b.recovery_window().renack_ms, 20);
    }
}
