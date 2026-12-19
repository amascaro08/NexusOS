//! The video decode thread of docs/archive/PORTING_PLAN.md section 4: a `crossbeam` bounded channel
//! of complete access units feeding a [`VideoDecoder`] that lives on its own `std` thread,
//! with decoded frames landing in a [`FrameMailbox`](nexus_media::FrameMailbox) for the
//! render thread.
//!
//! In the Qt app (`qt/src/streaming/NativeMediaPipeline.cpp`) the H.264 decoder ran inline
//! on the transport's pump thread and `VideoFrameMailbox` hopped the frame to the GUI
//! thread. Here the pump thread only hands the access unit over and never waits: when the
//! decoder falls behind the channel is full, the access unit is dropped and the pipeline
//! gates on the next IDR exactly as it does after a jitter-buffer drop.
//!
//! Decoder feedback (bad data, decode latency, frame size) flows back to the pipeline
//! through bounded timing samples and shared atomics that the pipeline polls with [`DecodeThread::take_feedback`],
//! so the decode thread never calls into the pipeline either.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError};
use nexus_media::{Error as MediaError, FrameSink, MailboxWriter, VideoDecoder};
use nexus_proto::video_jitter::AccessUnitTiming;
use parking_lot::Mutex;

/// Access units the pump thread may queue ahead of the decoder before dropping.
///
/// Frames reach this queue in bursts: Wi-Fi holds packets back and then delivers
/// several at once, and the jitter buffer releases every frame that waited behind a
/// keyframe the moment the keyframe is complete. With room for only four, a burst
/// overflowed the queue, one picture was dropped, and the stream waited for a new
/// keyframe, whose own burst overflowed the queue again: seconds of 15 fps on the Ally
/// (Dec 19 log), a loop iOS never enters because its decoder takes every frame. Thirty-
/// two frames (about half a second at 60 fps) hold such a burst; the decoder takes a
/// few milliseconds a frame, so the queue only fills while it catches up.
pub const QUEUE_DEPTH: usize = 32;

const LOG: &str = "Video";

/// Result of [`DecodeThread::submit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitOutcome {
    /// The access unit was queued for the decoder.
    Accepted,
    /// The queue was momentarily full: the access unit was dropped and the caller must
    /// wait for the next IDR and request a keyframe.
    DroppedFull,
    /// The decode thread is gone for good (the decoder could not be constructed, its
    /// thread panicked or could not be spawned): the access unit was discarded and no
    /// keyframe can help, so the caller must not request one. This is the C++
    /// `H264Decoder::decode` returning a null image while `!m_valid`.
    Unavailable,
}

/// Decode timing over one stats window (the C++ `m_maxDecodeMs`, plus an average).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DecodeLatency {
    /// Frames the window is based on.
    pub samples: u32,
    pub avg_ms: f64,
    pub max_ms: f64,
}

impl DecodeLatency {
    /// Average and maximum of a window of `samples` measurements in microseconds (the
    /// average is 0 for an empty window). Also used by the pipeline for the jitter wait.
    pub fn from_window(samples: u32, sum_us: u64, max_us: u64) -> Self {
        let avg_ms = if samples == 0 {
            0.0
        } else {
            sum_us as f64 / 1000.0 / f64::from(samples)
        };
        Self {
            samples,
            avg_ms,
            max_ms: max_us as f64 / 1000.0,
        }
    }
}

/// One paired input-side observation. This identifies a decoder call, not its
/// output frame: asynchronous/reordered decoder output is not mapped here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeInputTiming {
    pub source: AccessUnitTiming,
    pub generation: u32,
    pub queue_wait_us: u64,
    pub decode_call_us: u64,
}

/// Everything the decode thread reports back to the pipeline, accumulated since the last
/// [`DecodeThread::take_feedback`] call.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DecodeFeedback {
    /// The decoder rejected an access unit (`BadData`, missing parameter sets, or an
    /// invalidated session): request a keyframe and gate until the next IDR.
    pub want_keyframe: bool,
    /// Frames the decoder delivered to the mailbox in this window.
    pub frames: u32,
    /// Access units whose decode failed in this window.
    pub errors: u32,
    /// Time from `submit` to the decoder's output callback (`Frame::decode_latency`).
    pub decode: DecodeLatency,
    /// Time an access unit waited in the queue plus the synchronous `decode()` call.
    pub queue: DecodeLatency,
    /// Complete paired samples; queue wait excludes the synchronous decoder call.
    pub queue_wait: DecodeLatency,
    pub decode_call: DecodeLatency,
    pub timing_samples_dropped: u32,
    pub last_input: Option<DecodeInputTiming>,
    /// Size of the latest decoded frame, when one arrived.
    pub resolution: Option<(u32, u32)>,
}

/// A bounded channel keeps wait/call measurements paired even when feedback is read
/// concurrently. Overflow discards diagnostics, never video or transport work.
const TIMING_CAPACITY: usize = 64;

struct Timings {
    tx: Sender<(u32, u64, u64, Option<AccessUnitTiming>)>,
    rx: Receiver<(u32, u64, u64, Option<AccessUnitTiming>)>,
    dropped: AtomicU32,
}

impl Default for Timings {
    fn default() -> Self {
        let (tx, rx) = crossbeam_channel::bounded(TIMING_CAPACITY);
        Self {
            tx,
            rx,
            dropped: AtomicU32::new(0),
        }
    }
}

impl Timings {
    fn record(
        &self,
        generation: u32,
        wait: Duration,
        call: Duration,
        source: Option<AccessUnitTiming>,
    ) {
        if self
            .tx
            .try_send((
                generation,
                wait.as_micros() as u64,
                call.as_micros() as u64,
                source,
            ))
            .is_err()
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn take(
        &self,
        generation: u32,
    ) -> (DecodeLatency, DecodeLatency, u32, Option<DecodeInputTiming>) {
        let (mut count, mut wait_sum, mut wait_max, mut call_sum, mut call_max) = (0, 0, 0, 0, 0);
        let mut last_input = None;
        for (sample_generation, wait, call, source) in self.rx.try_iter().take(TIMING_CAPACITY) {
            if sample_generation != generation {
                continue;
            }
            last_input = source.map(|source| DecodeInputTiming {
                source,
                generation,
                queue_wait_us: wait,
                decode_call_us: call,
            });
            count += 1;
            wait_sum += wait;
            wait_max = wait_max.max(wait);
            call_sum += call;
            call_max = call_max.max(call);
        }
        (
            DecodeLatency::from_window(count, wait_sum, wait_max),
            DecodeLatency::from_window(count, call_sum, call_max),
            self.dropped.swap(0, Ordering::Relaxed),
            last_input,
        )
    }
}

/// Window accumulator shared between the owning thread, the decoder's output callback and
/// the pipeline. Counters are atomic; paired timings use a bounded non-blocking channel.
#[derive(Default)]
struct Shared {
    timings: Timings,
    generation: Arc<AtomicU32>,
    want_keyframe: AtomicBool,
    frames: AtomicU32,
    errors: AtomicU32,
    decode_sum_us: AtomicU64,
    decode_max_us: AtomicU64,
    queue_count: AtomicU32,
    queue_sum_us: AtomicU64,
    queue_max_us: AtomicU64,
    /// `width << 32 | height`, 0 when no frame was seen yet.
    resolution: AtomicU64,
    disconnected_logged: AtomicBool,
}

impl Shared {
    fn record(sum: &AtomicU64, max: &AtomicU64, elapsed: Duration) {
        let us = elapsed.as_micros() as u64;
        sum.fetch_add(us, Ordering::Relaxed);
        max.fetch_max(us, Ordering::Relaxed);
    }

    fn take_feedback(&self) -> DecodeFeedback {
        let (queue_wait, decode_call, timing_samples_dropped, last_input) =
            self.timings.take(self.generation.load(Ordering::Acquire));
        let frames = self.frames.swap(0, Ordering::Relaxed);
        let queue_count = self.queue_count.swap(0, Ordering::Relaxed);
        let packed = self.resolution.load(Ordering::Relaxed);
        DecodeFeedback {
            want_keyframe: self.want_keyframe.swap(false, Ordering::AcqRel),
            frames,
            errors: self.errors.swap(0, Ordering::Relaxed),
            decode: DecodeLatency::from_window(
                frames,
                self.decode_sum_us.swap(0, Ordering::Relaxed),
                self.decode_max_us.swap(0, Ordering::Relaxed),
            ),
            queue: DecodeLatency::from_window(
                queue_count,
                self.queue_sum_us.swap(0, Ordering::Relaxed),
                self.queue_max_us.swap(0, Ordering::Relaxed),
            ),
            queue_wait,
            decode_call,
            timing_samples_dropped,
            last_input,
            resolution: (packed != 0).then_some(((packed >> 32) as u32, packed as u32)),
        }
    }

    fn clear_window(&self) {
        self.take_feedback();
        self.resolution.store(0, Ordering::Relaxed);
    }
}

enum Msg {
    Au {
        data: Vec<u8>,
        t_received: Instant,
        generation: u32,
        source: Option<AccessUnitTiming>,
    },
    Reset,
}

/// Optional wake-up run after every decoded frame (`egui::Context::request_repaint`).
pub type FrameCallback = Box<dyn Fn() + Send + Sync>;

/// Handle to the decode thread. Dropping it closes the queue and joins the thread.
pub struct DecodeThread {
    tx: Option<Sender<Msg>>,
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

impl DecodeThread {
    /// Spawns the decode thread. `make_decoder` runs on the new thread and receives the
    /// [`FrameSink`] the decoder must deliver frames to; the sink writes into `mailbox`,
    /// records frame statistics and runs `on_frame`.
    pub fn spawn<D, F>(
        mailbox: MailboxWriter,
        on_frame: Option<FrameCallback>,
        make_decoder: F,
    ) -> Self
    where
        D: VideoDecoder + 'static,
        F: FnOnce(FrameSink) -> D + Send + 'static,
    {
        let (tx, rx) = crossbeam_channel::bounded::<Msg>(QUEUE_DEPTH);
        let shared = Arc::new(Shared {
            generation: mailbox.generation_guard(),
            ..Shared::default()
        });
        let mailbox = Arc::new(Mutex::new(mailbox));
        let thread_shared = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name("xcloud-video-decode".into())
            .spawn(move || {
                let sink = frame_sink(Arc::clone(&mailbox), Arc::clone(&thread_shared), on_frame);
                let decoder = make_decoder(sink);
                run(rx, decoder, mailbox, thread_shared);
            });
        let handle = match handle {
            Ok(handle) => Some(handle),
            Err(err) => {
                tracing::error!(target: LOG, error = %err, "failed to spawn the video decode thread");
                None
            }
        };
        Self {
            tx: Some(tx),
            shared,
            handle,
        }
    }

    /// Spawns the thread with the VideoToolbox decoder (`NEXUSOS_SOFTWARE_VIDEO` honoured).
    #[cfg(target_os = "macos")]
    pub fn with_videotoolbox(mailbox: MailboxWriter, on_frame: Option<FrameCallback>) -> Self {
        Self::spawn(mailbox, on_frame, nexus_media::vt::VtDecoder::with_defaults)
    }

    /// Queues one complete Annex-B access unit. Never blocks: a full queue drops the
    /// access unit and returns [`SubmitOutcome::DroppedFull`]; once the thread has exited
    /// every call returns [`SubmitOutcome::Unavailable`].
    pub fn submit(&self, au: &[u8], t_received: Instant) -> SubmitOutcome {
        self.submit_observed(au, t_received, None)
    }

    pub fn submit_observed(
        &self,
        au: &[u8],
        t_received: Instant,
        source: Option<AccessUnitTiming>,
    ) -> SubmitOutcome {
        let Some(tx) = self.tx.as_ref() else {
            return SubmitOutcome::Unavailable;
        };
        let msg = Msg::Au {
            data: au.to_vec(),
            t_received,
            generation: self.shared.generation.load(Ordering::Acquire),
            source,
        };
        match tx.try_send(msg) {
            Ok(()) => SubmitOutcome::Accepted,
            Err(TrySendError::Full(_)) => SubmitOutcome::DroppedFull,
            Err(TrySendError::Disconnected(_)) => {
                // The receiver lives in the thread closure: a failed spawn, a panicking
                // decoder constructor or a dead thread all end up here.
                if !self
                    .shared
                    .disconnected_logged
                    .swap(true, Ordering::Relaxed)
                {
                    tracing::error!(target: LOG, "video decode thread is gone; discarding access units");
                }
                SubmitOutcome::Unavailable
            }
        }
    }

    /// Discards queued access units, flushes the decoder and clears the mailbox so the
    /// render thread does not keep showing the previous stream. Never blocks: queued
    /// access units of the old stream are skipped by the thread, which performs the
    /// flush as soon as it sees the new generation.
    pub fn reset(&self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        self.shared.clear_window();
        if let Some(tx) = self.tx.as_ref() {
            // A full queue is fine: the stale access units already queued carry the old
            // generation and trigger the same flush when the thread reaches them.
            let _ = tx.try_send(Msg::Reset);
        }
    }

    /// Takes the feedback accumulated since the previous call and starts a new window.
    pub fn take_feedback(&self) -> DecodeFeedback {
        self.shared.take_feedback()
    }

    /// Latest accepted decoded output dimensions; cleared with the decode window on reset.
    pub fn decoded_resolution(&self) -> Option<(u32, u32)> {
        let packed = self.shared.resolution.load(Ordering::Relaxed);
        (packed != 0).then_some(((packed >> 32) as u32, packed as u32))
    }

    /// Access units currently waiting for the decoder.
    pub fn queue_len(&self) -> usize {
        self.tx.as_ref().map_or(0, Sender::len)
    }

    /// `false` once the decode thread has exited (decoder construction panicked, …).
    pub fn is_alive(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }
}

impl Drop for DecodeThread {
    fn drop(&mut self) {
        // Closing the channel ends the thread's receive loop.
        self.tx = None;
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            tracing::error!(target: LOG, "video decode thread panicked");
        }
    }
}

fn frame_sink(
    mailbox: Arc<Mutex<MailboxWriter>>,
    shared: Arc<Shared>,
    on_frame: Option<FrameCallback>,
) -> FrameSink {
    Box::new(move |frame| {
        let latency = frame.decode_latency();
        let resolution = (u64::from(frame.width) << 32) | u64::from(frame.height);
        if !mailbox.lock().submit_checked(frame) {
            return;
        }
        shared.frames.fetch_add(1, Ordering::Relaxed);
        Shared::record(&shared.decode_sum_us, &shared.decode_max_us, latency);
        shared.resolution.store(resolution, Ordering::Relaxed);
        if let Some(cb) = on_frame.as_ref() {
            cb();
        }
    })
}

fn run<D: VideoDecoder>(
    rx: Receiver<Msg>,
    mut decoder: D,
    mailbox: Arc<Mutex<MailboxWriter>>,
    shared: Arc<Shared>,
) {
    let mut applied_generation = shared.generation.load(Ordering::Acquire);
    let mut next_input_id = Some(0u64);
    let apply_reset = |decoder: &mut D, applied: &mut u32| {
        let current = shared.generation.load(Ordering::Acquire);
        if *applied != current {
            // Pending frames are still delivered to the sink by `flush`; clear afterwards so
            // nothing of the old stream survives in the mailbox.
            decoder.flush();
            mailbox.lock().clear();
            *applied = current;
        }
    };

    for msg in rx {
        match msg {
            Msg::Reset => apply_reset(&mut decoder, &mut applied_generation),
            Msg::Au {
                data,
                t_received,
                generation,
                source,
            } => {
                apply_reset(&mut decoder, &mut applied_generation);
                if generation != applied_generation {
                    continue; // queued before a reset: belongs to the previous stream
                }
                let started = Instant::now();
                let waited = started.saturating_duration_since(t_received);
                next_input_id = next_input_id.and_then(|n| n.checked_add(1));
                let identity =
                    source
                        .zip(next_input_id)
                        .map(|(s, input_id)| nexus_media::SourceTiming {
                            input_id,
                            generation,
                            rtp_timestamp: s.rtp_timestamp,
                            first_packet_ms: s.first_packet_ms,
                            complete_ms: s.complete_ms,
                            emitted_ms: s.emitted_ms,
                        });
                let result = decoder.decode_traced(&data, t_received, identity);
                shared
                    .timings
                    .record(generation, waited, started.elapsed(), source);
                match result {
                    Ok(()) => {}
                    Err(
                        MediaError::BadData
                        | MediaError::WaitingForParameterSets
                        | MediaError::InvalidSession,
                    ) => {
                        shared.errors.fetch_add(1, Ordering::Relaxed);
                        shared.want_keyframe.store(true, Ordering::Release);
                    }
                    Err(err) => {
                        shared.errors.fetch_add(1, Ordering::Relaxed);
                        shared.want_keyframe.store(true, Ordering::Release);
                        tracing::error!(target: LOG, error = %err, "video decode failed");
                    }
                }
                Shared::record(
                    &shared.queue_sum_us,
                    &shared.queue_max_us,
                    t_received.elapsed(),
                );
                shared.queue_count.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    decoder.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_media::{ColorInfo, Frame, FrameMailbox, NativeBuffer};
    use std::sync::atomic::AtomicU64 as Delay;

    /// Records every access unit, optionally sleeps per decode, emits one frame per
    /// access unit and fails on a configurable marker byte.
    struct FakeDecoder {
        sink: FrameSink,
        log: Arc<Mutex<Vec<Vec<u8>>>>,
        delay_ms: Arc<Delay>,
        flushes: Arc<AtomicU32>,
        gate: Option<(Sender<()>, Receiver<()>)>,
    }

    impl VideoDecoder for FakeDecoder {
        fn decode(&mut self, au: &[u8], t_received: Instant) -> nexus_media::Result<()> {
            self.decode_traced(au, t_received, None)
        }
        fn decode_traced(
            &mut self,
            au: &[u8],
            t_received: Instant,
            source: Option<nexus_media::SourceTiming>,
        ) -> nexus_media::Result<()> {
            // Log before the simulated decode time so a test that waits for the log entry
            // gets the whole delay as its window to act while this access unit is "busy".
            self.log.lock().push(au.to_vec());
            if let Some((entered, resume)) = &self.gate {
                entered.send(()).unwrap();
                resume.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            let delay = self.delay_ms.load(Ordering::Relaxed);
            if delay > 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
            if au.first() == Some(&0xff) {
                return Err(MediaError::BadData);
            }
            let now = Instant::now();
            (self.sink)(Frame {
                source,
                buf: NativeBuffer::Nv12Cpu {
                    y: vec![au.first().copied().unwrap_or(0); 4],
                    uv: vec![0; 2],
                    y_stride: 2,
                    uv_stride: 2,
                },
                width: 2,
                height: 2,
                color: ColorInfo::default(),
                t_received,
                t_submitted: t_received,
                t_decoded: now,
            });
            Ok(())
        }

        fn flush(&mut self) {
            self.flushes.fetch_add(1, Ordering::Relaxed);
        }
    }

    struct Harness {
        thread: DecodeThread,
        reader: nexus_media::MailboxReader,
        log: Arc<Mutex<Vec<Vec<u8>>>>,
        delay_ms: Arc<Delay>,
        flushes: Arc<AtomicU32>,
        repaints: Arc<AtomicU32>,
    }

    fn harness(delay_ms: u64) -> Harness {
        harness_with_gate(delay_ms, None)
    }
    fn harness_with_gate(delay_ms: u64, gate: Option<(Sender<()>, Receiver<()>)>) -> Harness {
        let (writer, reader) = FrameMailbox::open();
        let log = Arc::new(Mutex::new(Vec::new()));
        let delay = Arc::new(Delay::new(delay_ms));
        let flushes = Arc::new(AtomicU32::new(0));
        let repaints = Arc::new(AtomicU32::new(0));
        let (log2, delay2, flushes2, repaints2) = (
            Arc::clone(&log),
            Arc::clone(&delay),
            Arc::clone(&flushes),
            Arc::clone(&repaints),
        );
        let thread = DecodeThread::spawn(
            writer,
            Some(Box::new(move || {
                repaints2.fetch_add(1, Ordering::Relaxed);
            })),
            move |sink| FakeDecoder {
                sink,
                log: log2,
                delay_ms: delay2,
                flushes: flushes2,
                gate,
            },
        );
        Harness {
            thread,
            reader,
            log,
            delay_ms: delay,
            flushes,
            repaints,
        }
    }

    fn wait_until(mut cond: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !cond() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the decode thread"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn reset_during_known_decode_rejects_the_late_frame_without_a_repaint() {
        let (entered, decoding) = crossbeam_channel::bounded(1);
        let (resume, wait) = crossbeam_channel::bounded(1);
        let mut h = harness_with_gate(0, Some((entered, wait)));
        let source = AccessUnitTiming {
            rtp_timestamp: 100,
            first_packet_ms: 1,
            complete_ms: 2,
            emitted_ms: 3,
        };
        h.thread.submit_observed(&[1], Instant::now(), Some(source));
        decoding.recv_timeout(Duration::from_secs(5)).unwrap();
        h.thread.reset();
        resume.send(()).unwrap();
        wait_until(|| h.flushes.load(Ordering::Relaxed) > 0);
        assert_eq!(h.repaints.load(Ordering::Relaxed), 0);
        assert!(h.reader.latest().is_none());
        assert_eq!(h.reader.stats().stale_rejected, 1);
        h.thread.submit_observed(&[2], Instant::now(), Some(source));
        decoding.recv_timeout(Duration::from_secs(5)).unwrap();
        resume.send(()).unwrap();
        wait_until(|| h.repaints.load(Ordering::Relaxed) == 1);
        let frame = h.reader.take_latest().unwrap();
        assert_eq!(frame.source.unwrap().generation, 1);
        assert_eq!(h.reader.stats().published, 1);
    }

    #[test]
    fn latency_window_averages_in_milliseconds() {
        let w = DecodeLatency::from_window(4, 10_000, 4_500);
        assert_eq!(w.samples, 4);
        assert!((w.avg_ms - 2.5).abs() < f64::EPSILON);
        assert!((w.max_ms - 4.5).abs() < f64::EPSILON);
        assert_eq!(
            DecodeLatency::from_window(0, 0, 0),
            DecodeLatency::default()
        );
    }

    #[test]
    fn paired_timings_are_bounded_and_distinguish_wait_from_decode_call() {
        let timings = Timings::default();
        for _ in 0..TIMING_CAPACITY + 3 {
            timings.record(0, Duration::from_millis(12), Duration::from_millis(3), None);
        }
        let (wait, call, dropped, _) = timings.take(0);
        assert_eq!(wait.samples, TIMING_CAPACITY as u32);
        assert_eq!(wait.avg_ms, 12.0);
        assert_eq!(call.avg_ms, 3.0);
        assert_eq!(dropped, 3);
        let (wait, call, dropped, _) = timings.take(0);
        assert_eq!((wait.samples, call.samples, dropped), (0, 0, 0));
        timings.record(0, Duration::from_secs(5), Duration::from_secs(2), None);
        timings.record(1, Duration::from_millis(1), Duration::from_millis(2), None);
        let (wait, call, _, _) = timings.take(1);
        assert_eq!((wait.samples, wait.avg_ms, call.avg_ms), (1, 1.0, 2.0));
    }

    #[test]
    fn input_identity_and_timings_stay_paired_across_generation_changes() {
        let timings = Timings::default();
        let old = AccessUnitTiming {
            rtp_timestamp: 123,
            first_packet_ms: 1,
            complete_ms: 5,
            emitted_ms: 9,
        };
        let new = AccessUnitTiming {
            rtp_timestamp: 456,
            first_packet_ms: 10,
            complete_ms: 15,
            emitted_ms: 19,
        };
        timings.record(
            0,
            Duration::from_millis(50),
            Duration::from_millis(20),
            Some(old),
        );
        timings.record(
            1,
            Duration::from_millis(3),
            Duration::from_millis(4),
            Some(new),
        );
        let (wait, call, _, input) = timings.take(1);
        assert_eq!((wait.avg_ms, call.avg_ms), (3.0, 4.0));
        let input = input.unwrap();
        assert_eq!(
            (
                input.source,
                input.generation,
                input.queue_wait_us,
                input.decode_call_us
            ),
            (new, 1, 3000, 4000)
        );
        for i in 0..TIMING_CAPACITY + 1 {
            let source = AccessUnitTiming {
                rtp_timestamp: i as u32,
                ..new
            };
            timings.record(
                1,
                Duration::from_micros(i as u64),
                Duration::from_micros(i as u64 * 2),
                Some(source),
            );
        }
        let (_, _, omitted, input) = timings.take(1);
        assert_eq!(omitted, 1);
        let input = input.unwrap();
        assert_eq!(input.source.rtp_timestamp, TIMING_CAPACITY as u32 - 1);
        assert_eq!(
            (input.queue_wait_us, input.decode_call_us),
            (
                (TIMING_CAPACITY - 1) as u64,
                (TIMING_CAPACITY - 1) as u64 * 2
            )
        );
        // Configuration-only calls have no picture identity; never reuse the previous AU.
        timings.record(1, Duration::ZERO, Duration::ZERO, None);
        assert!(timings.take(1).3.is_none());
    }

    #[test]
    fn observed_input_reaches_the_actual_decode_thread() {
        let mut h = harness(0);
        let source = AccessUnitTiming {
            rtp_timestamp: 9876,
            first_packet_ms: 10,
            complete_ms: 20,
            emitted_ms: 30,
        };
        assert_eq!(
            h.thread.submit_observed(&[7], Instant::now(), Some(source)),
            SubmitOutcome::Accepted
        );
        wait_until(|| h.thread.shared.queue_count.load(Ordering::Relaxed) > 0);
        let feedback = h.thread.take_feedback();
        assert_eq!(feedback.last_input.unwrap().source, source);
        assert_eq!(feedback.last_input.unwrap().generation, 0);
        let frame = h.reader.take_latest().unwrap();
        assert_eq!(frame.source.unwrap().rtp_timestamp, source.rtp_timestamp);
        assert_eq!(frame.source.unwrap().generation, 0);
        assert_eq!(frame.source.unwrap().input_id, 1);
        h.thread.reset();
        assert!(h.thread.take_feedback().last_input.is_none());
        wait_until(|| h.flushes.load(Ordering::Relaxed) > 0);
        assert_eq!(
            h.thread.submit_observed(&[8], Instant::now(), Some(source)),
            SubmitOutcome::Accepted
        );
        wait_until(|| h.thread.shared.queue_count.load(Ordering::Relaxed) > 0);
        let frame = h.reader.take_latest().unwrap();
        assert_eq!(frame.source.unwrap().generation, 1);
        assert_eq!(frame.source.unwrap().input_id, 2);
        assert_eq!(frame.source.unwrap().rtp_timestamp, source.rtp_timestamp);
    }

    #[test]
    fn decodes_in_order_and_fills_the_mailbox() {
        let mut h = harness(0);
        for i in 1..=10u8 {
            assert_eq!(
                h.thread.submit(&[i, 0, 0], Instant::now()),
                SubmitOutcome::Accepted
            );
            wait_until(|| h.log.lock().len() == usize::from(i));
        }
        let aus: Vec<u8> = h.log.lock().iter().map(|au| au[0]).collect();
        assert_eq!(aus, (1..=10).collect::<Vec<u8>>());
        let frame = h.reader.take_latest().expect("a decoded frame");
        assert_eq!(frame.width, 2);
        assert_eq!(h.repaints.load(Ordering::Relaxed), 10);
        let fb = h.thread.take_feedback();
        assert_eq!(fb.frames, 10);
        assert_eq!(fb.resolution, Some((2, 2)));
        assert!(!fb.want_keyframe);
        assert_eq!(fb.queue.samples, 10);
        // The window restarts after the read.
        assert_eq!(h.thread.take_feedback().frames, 0);
    }

    #[test]
    fn drops_when_the_queue_is_full() {
        let h = harness(200);
        let now = Instant::now();
        // The first one is taken by the thread almost immediately and blocks it; the
        // queue then holds QUEUE_DEPTH more.
        assert_eq!(h.thread.submit(&[1], now), SubmitOutcome::Accepted);
        wait_until(|| !h.log.lock().is_empty());
        for i in 2..=(QUEUE_DEPTH as u8 + 1) {
            assert_eq!(h.thread.submit(&[i], now), SubmitOutcome::Accepted);
        }
        assert_eq!(h.thread.queue_len(), QUEUE_DEPTH);
        let t = Instant::now();
        assert_eq!(h.thread.submit(&[99], now), SubmitOutcome::DroppedFull);
        assert!(
            t.elapsed() < Duration::from_millis(50),
            "submit must not block"
        );
        h.delay_ms.store(0, Ordering::Relaxed);
        wait_until(|| h.log.lock().len() == QUEUE_DEPTH + 1);
        assert!(h.log.lock().iter().all(|au| au[0] != 99));
    }

    #[test]
    fn reset_skips_stale_access_units_flushes_and_clears_the_mailbox() {
        let mut h = harness(100);
        let now = Instant::now();
        assert_eq!(h.thread.submit(&[1], now), SubmitOutcome::Accepted);
        wait_until(|| h.log.lock().len() == 1);
        for i in 2..=4u8 {
            assert_eq!(h.thread.submit(&[i], now), SubmitOutcome::Accepted);
        }
        let t = Instant::now();
        h.thread.reset();
        assert!(
            t.elapsed() < Duration::from_millis(50),
            "reset must not block"
        );
        h.delay_ms.store(0, Ordering::Relaxed);
        // The reset marker took the last queue slot; once the thread has skipped the stale
        // access units (2..4) and applied the reset, the new stream's access unit goes in.
        wait_until(|| h.thread.queue_len() == 0);
        assert_eq!(
            h.thread.submit(&[7], Instant::now()),
            SubmitOutcome::Accepted
        );
        wait_until(|| h.log.lock().len() == 2);
        assert_eq!(h.log.lock()[1], vec![7]);
        assert_eq!(h.flushes.load(Ordering::Relaxed), 1);
        // The frame of the old stream was cleared; the new stream's frame is what the
        // render thread sees.
        let frame = h.reader.take_latest().expect("new stream frame");
        let (y, ..) = frame.nv12_planes().expect("cpu planes");
        assert_eq!(y[0], 7);
    }

    #[test]
    fn reset_without_traffic_still_clears_the_mailbox() {
        let mut h = harness(0);
        h.thread.submit(&[3], Instant::now());
        wait_until(|| h.log.lock().len() == 1);
        // Decoder entry is logged before its output reaches the mailbox. Wait for
        // publication itself so reset is tested after a real unread frame exists.
        wait_until(|| h.reader.has_new());
        h.thread.reset();
        wait_until(|| h.flushes.load(Ordering::Relaxed) == 1);
        // The clear follows the flush; `latest` peeks without consuming the wake-up.
        wait_until(|| h.reader.latest().is_none());
        assert!(h.reader.take_latest().is_none());
    }

    #[test]
    fn bad_data_asks_for_a_keyframe() {
        let h = harness(0);
        h.thread.submit(&[0xff, 1], Instant::now());
        wait_until(|| h.log.lock().len() == 1);
        // The worker increments errors before publishing the recovery flag. Wait
        // for that Release store so feedback cannot be consumed between the two.
        wait_until(|| h.thread.shared.want_keyframe.load(Ordering::Acquire));
        let fb = h.thread.take_feedback();
        assert!(fb.want_keyframe);
        assert_eq!(fb.errors, 1);
        assert_eq!(fb.frames, 0);
        assert!(!h.thread.take_feedback().want_keyframe, "flag is one-shot");
    }

    #[test]
    fn a_dead_decode_thread_reports_unavailable_not_a_full_queue() {
        let (writer, _reader) = FrameMailbox::open();
        let thread = DecodeThread::spawn(writer, None, |_sink| -> FakeDecoder {
            panic!("no video decoder on this machine")
        });
        wait_until(|| !thread.is_alive());
        // The C++ decoder answered every call with a null image while `!m_valid`; the
        // pipeline must be told the decoder is gone, not that the queue is full, or it
        // would request keyframes for the rest of the session.
        assert_eq!(
            thread.submit(&[1], Instant::now()),
            SubmitOutcome::Unavailable
        );
        assert_eq!(
            thread.submit(&[2], Instant::now()),
            SubmitOutcome::Unavailable,
            "every access unit, not only the first"
        );
        assert_eq!(thread.queue_len(), 0);
        assert!(!thread.take_feedback().want_keyframe);
    }

    #[test]
    fn drop_joins_the_thread_and_flushes() {
        let h = harness(0);
        let flushes = Arc::clone(&h.flushes);
        assert!(h.thread.is_alive());
        drop(h);
        assert_eq!(flushes.load(Ordering::Relaxed), 1);
    }
}
