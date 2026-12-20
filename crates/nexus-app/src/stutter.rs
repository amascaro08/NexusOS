//! Bounded one-Hz pipeline observations. These detect pipeline irregularity, not
//! compositor/display stutter. Reports contain typed measurements only, never logs,
//! game/account/network identifiers or arbitrary service error strings.

use crate::state::StreamSnapshot;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const SAMPLES: usize = 30;
pub const EVENTS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Evidence {
    DecoderRejectedData,
    DecoderQueueOverflow,
    PacerInputOverflow,
    PacketRecovery,
    Unknown,
    UserMarked,
    GpuPreparationBudget,
    SystemCpuPressure,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sample {
    pub second: u64,
    pub input_gap_ms: u64,
    /// Legacy JSON name: interval between ordered AU releases, not packet assembly duration.
    pub assembly_gap_ms: u64,
    pub input_fps: f64,
    /// Frames available at the decoder callback, before pacing.
    pub decoded_available_fps: Option<f64>,
    /// Delivery to the mailbox, after the optional pacer.
    pub delivered_fps: f64,
    pub queue_wait_ms: f64,
    pub decode_call_ms: f64,
    #[serde(default)]
    pub packet_assembly_ms: Option<f64>,
    #[serde(default)]
    pub packet_assembly_max_ms: Option<f64>,
    #[serde(default)]
    pub ordered_wait_ms: Option<f64>,
    #[serde(default)]
    pub ordered_wait_max_ms: Option<f64>,
    pub packets_missing: u32,
    pub nack_requests: u32,
    pub incomplete_frames: u32,
    pub queue_drops: u32,
    pub decode_errors: u32,
    pub pacer_input_drops: u64,
    #[serde(default)]
    pub pacer_evictions: u64,
    pub rtt_ms: Option<f64>,
    #[serde(default)]
    pub network_interarrival_jitter_ms: Option<f64>,
    pub gpu_execution_ms: Option<f64>,
    pub frame_age_ms: Option<f64>,
    pub render_completion_upper_bound_ms: Option<f64>,
    /// Existing platform sensors are sampled at most once per five seconds.
    pub battery_percent: Option<u8>,
    pub battery_power_sensor_watts: Option<f64>,
    pub ac_online: Option<bool>,
    pub wifi_signal_percent: Option<u8>,
    pub observed_ap_changes: Option<u32>,
    pub observed_ipv4_changes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub second: u64,
    pub gap_ms: u64,
    pub observation: Observation,
    /// Supporting evidence, not a claimed root cause. Packet recovery is not proof
    /// of Wi-Fi congestion; queue overflow can itself follow a network burst.
    pub evidence: Evidence,
    pub confidence: Confidence,
    /// Heuristic interval band relative to requested FPS, not measured visibility.
    #[serde(default)]
    pub severity: Option<SeverityBand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_evidence: Option<Evidence>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SeverityBand {
    MinorInterval,
    MicrostutterRange,
    SignificantGap,
    ShortFreezeRange,
    ExtendedFreezeRange,
    UserMarker,
}
pub fn severity_band(gap_ms: u64, requested_fps: i32) -> SeverityBand {
    let frame_millis = u128::from(gap_ms) * requested_fps.clamp(1, 240) as u128;
    if frame_millis >= 60_000 {
        SeverityBand::ExtendedFreezeRange
    } else if frame_millis >= 15_000 {
        SeverityBand::ShortFreezeRange
    } else if frame_millis >= 6_000 {
        SeverityBand::SignificantGap
    } else if frame_millis >= 2_500 {
        SeverityBand::MicrostutterRange
    } else {
        SeverityBand::MinorInterval
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum Observation {
    DecoderInputInterval,
    MailboxDeliveryGap,
    UserMarker,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum Confidence {
    ObservationOnly,
    PossibleContribution,
}

/// Latest recorded decoder input only. No output/display mapping is inferred.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputTrace {
    pub source: nexus_proto::video_jitter::AccessUnitTiming,
    pub decoder_generation: u32,
    pub queue_wait_us: u64,
    pub decode_call_us: u64,
}
impl From<nexus_stream::decode_thread::DecodeInputTiming> for InputTrace {
    fn from(t: nexus_stream::decode_thread::DecodeInputTiming) -> Self {
        Self {
            source: t.source,
            decoder_generation: t.generation,
            queue_wait_us: t.queue_wait_us,
            decode_call_us: t.decode_call_us,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StutterReport {
    pub schema: u32,
    pub id: String,
    pub version: String,
    pub os: String,
    pub architecture: String,
    pub remote_play: bool,
    pub requested_fps: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_requested_size: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoded_size: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_output_height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_history: Option<nexus_stream::startup::History>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_preparation: Option<nexus_stream::startup::Preparation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_source: Option<crate::state::InputSourceStats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_path: Option<nexus_stream::orchestrator::InputPathStats>,
    pub hardware_decode_requested: bool,
    pub zero_copy_requested: bool,
    pub smooth_playback_requested: bool,
    pub vsync_requested: bool,
    pub width: i32,
    pub height: i32,
    pub threshold_ms: u64,
    pub total_events: u64,
    pub last_assembled: Option<nexus_proto::video_jitter::AccessUnitTiming>,
    pub last_recorded_input: Option<InputTrace>,
    /// Latest one-Hz callback summary, not a per-event display measurement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_output_timing: Option<crate::output_timing::OutputStats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_mailbox_counts: Option<crate::output_timing::MailboxCounts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_recovery: Option<NetworkRecovery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_pacing: Option<crate::timestamp_pacer::Stats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_health: Option<crate::state::AudioHealth>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presentation: Option<crate::presentation::Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_load: Option<nexus_platform::load::Load>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyframe_recovery: Option<KeyframeRecovery>,
    pub samples: VecDeque<Sample>,
    pub events: VecDeque<Event>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct KeyframeRecovery {
    pub requests_enqueued: u64,
    pub observed_total_wait_ms: u64,
    pub observed_current_wait_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkRecovery {
    pub adaptive_requested: bool,
    pub bitrate_ceiling_kbps: u32,
    pub incomplete_frame_window: Option<nexus_proto::video_jitter::RecoveryWindow>,
    pub arrivals_after_nack: u32,
    pub after_nack_delay_sum_ms: u64,
    pub after_nack_delay_max_ms: u64,
}

impl StutterReport {
    pub fn markdown(&self) -> Result<String, String> {
        if self.schema != 1
            || self.id.is_empty()
            || self.id.len() > 32
            || !self.id.bytes().all(|c| c.is_ascii_hexdigit())
            || self.version.is_empty()
            || self.version.len() > 32
            || !self
                .version
                .bytes()
                .all(|c| c.is_ascii_digit() || c == b'.')
            || !["linux", "macos", "windows"].contains(&self.os.as_str())
            || !["x86_64", "aarch64", "x86", "arm"].contains(&self.architecture.as_str())
            || self.samples.len() > SAMPLES
            || self.events.len() > EVENTS
        {
            return Err("Report metadata or bounds are invalid".into());
        }
        let mut json = serde_json::to_string_pretty(self).map_err(|_| "Report encoding failed")?;
        // Preserve the full bounded context when whitespace alone would exceed the
        // existing payload limit. The schema/data/cap do not change.
        if json.len() > 32_000 {
            json = serde_json::to_string(self).map_err(|_| "Report encoding failed")?;
        }
        // Preserve samples/events and the latest setup attempt. Older setup attempts
        // may be omitted only to fit the unchanged public payload cap. The source
        // report and the separate local setup-history export remain intact.
        if json.len() > 32_000 && self.startup_history.is_some() {
            let mut bounded = self.clone();
            while json.len() > 32_000 {
                let history = bounded.startup_history.as_mut().unwrap();
                if history.attempts.iter().flatten().count() <= 1 {
                    break;
                }
                let first = history.attempts.iter().position(Option::is_some).unwrap();
                history.attempts.copy_within(first + 1.., first);
                history.attempts[nexus_stream::startup::RETAINED_ATTEMPTS - 1] = None;
                history.omitted_attempts = history.omitted_attempts.saturating_add(1);
                json = serde_json::to_string(&bounded).map_err(|_| "Report encoding failed")?;
            }
        }
        if json.len() > 32_000 {
            // Keep every retained sample/event and all integer IDs/counters. The
            // optional extra metadata can push full-precision floating formatting
            // past the cap; 0.001-unit precision is sufficient for these sampled
            // ms/FPS/watt observations. Never mutate the source/local snapshot.
            let mut value: serde_json::Value =
                serde_json::from_str(&json).map_err(|_| "Report encoding failed")?;
            round_report_floats(&mut value);
            json = serde_json::to_string(&value).map_err(|_| "Report encoding failed")?;
            if json.len() > 32_000 {
                return Err("Report exceeded its size limit".into());
            }
        }
        Ok(format!(
            "<!-- nexusos-stutter-report:v1:{} -->\nNexusOS structured stutter diagnostics.\n\nObserved decoder-input irregularities and user markers; actual display timing is unavailable. Native paths carry verified input/output metadata where available; missing metadata remains unknown. Nominal RTP-clock phase is observation-only, not latency or proof of source-clock drift. Evidence identifies possible contributions, not a proven root cause. Context is sampled once per second; short events and discarded older history may be absent. Includes available GPU timing, battery power and network-quality sensors (platform sensors refresh at most once per five seconds), plus requested settings; these are not proof of the effective decoder/display configuration. No raw application logs, account/network identifiers or gameplay media are included.\n\n```json\n{}\n```",
            self.id, json
        ))
    }
}

fn round_report_floats(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Number(number) if number.is_f64() => {
            if let Some(v) = number.as_f64() {
                let scaled = v * 1000.0;
                if scaled.is_finite() {
                    *value = serde_json::json!(scaled.round() / 1000.0);
                }
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                round_report_floats(value);
            }
        }
        serde_json::Value::Object(values) => {
            for value in values.values_mut() {
                round_report_floats(value);
            }
        }
        _ => {}
    }
}

#[derive(Default)]
pub struct Monitor {
    report: Option<StutterReport>,
    next: f64,
    start: f64,
    previous: Option<Sample>,
    last_window: u64,
    serial: u64,
    progress_at: f64,
    connected: bool,
    available_serial: u64,
    sampled_at: f64,
    capture_until: f64,
    captured: Option<StutterReport>,
}

fn measured(v: f64) -> Option<f64> {
    (v.is_finite() && v > 0.0).then_some(v)
}

fn finite(v: f64) -> f64 {
    if v.is_finite() && v >= 0.0 { v } else { 0.0 }
}

impl Monitor {
    pub fn begin(
        &mut self,
        now: f64,
        version: &str,
        remote_play: bool,
        threshold_ms: u32,
        fps: i32,
    ) {
        *self = Self::default();
        self.start = now;
        self.progress_at = now;
        let frame_ms = 1000.0 / f64::from(fps.clamp(1, 240));
        self.report = Some(StutterReport {
            schema: 1,
            id: format!(
                "{:x}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
            version: version.into(),
            os: std::env::consts::OS.into(),
            architecture: std::env::consts::ARCH.into(),
            remote_play,
            requested_fps: fps,
            startup_history: None,
            startup_preparation: None,
            input_source: None,
            input_path: None,
            startup_requested_size: None,
            decoded_size: None,
            local_output_height: None,
            hardware_decode_requested: false,
            zero_copy_requested: false,
            smooth_playback_requested: false,
            vsync_requested: false,
            width: 0,
            height: 0,
            threshold_ms: u64::from(threshold_ms.clamp(25, 1000))
                .max((frame_ms * 2.0).ceil() as u64),
            total_events: 0,
            last_assembled: None,
            last_recorded_input: None,
            last_output_timing: None,
            last_mailbox_counts: None,
            network_recovery: None,
            timestamp_pacing: None,
            audio_health: None,
            presentation: None,
            system_load: None,
            keyframe_recovery: None,
            samples: VecDeque::with_capacity(SAMPLES),
            events: VecDeque::with_capacity(EVENTS),
        });
    }

    pub fn due(&self, now: f64) -> bool {
        self.report.is_some() && now >= self.next
    }

    pub fn mark(&mut self, now: f64) {
        if let Some(r) = &mut self.report {
            push_event(
                r,
                Event {
                    second: (now - self.start).max(0.0) as u64,
                    gap_ms: 0,
                    observation: Observation::UserMarker,
                    evidence: Evidence::UserMarked,
                    confidence: Confidence::ObservationOnly,
                    severity: None,
                    secondary_evidence: None,
                },
            );
            self.capture_until = now + 3.0;
        }
    }

    pub fn preferences(&mut self, settings: &crate::state::AppSettings) {
        if let Some(r) = &mut self.report {
            r.hardware_decode_requested = settings.hardware_decode;
            r.zero_copy_requested = settings.zero_copy_video;
            r.smooth_playback_requested = settings.smooth_playback;
            r.vsync_requested = settings.present_mode == "fifo";
            r.timestamp_pacing = settings
                .timestamp_pacing
                .then_some(r.timestamp_pacing.unwrap_or_default());
            let recovery = r.network_recovery.get_or_insert(NetworkRecovery {
                adaptive_requested: false,
                bitrate_ceiling_kbps: 0,
                incomplete_frame_window: None,
                arrivals_after_nack: 0,
                after_nack_delay_sum_ms: 0,
                after_nack_delay_max_ms: 0,
            });
            recovery.adaptive_requested = settings.adaptive_network;
            recovery.bitrate_ceiling_kbps = settings.bitrate_ceiling_kbps;
        }
    }
    pub fn observe(&mut self, now: f64, s: &StreamSnapshot) {
        self.observe_with_platform(now, s, None);
    }
    pub fn observe_with_platform(
        &mut self,
        now: f64,
        s: &StreamSnapshot,
        platform: Option<&nexus_platform::status::StatusSnapshot>,
    ) {
        if !self.due(now) {
            return;
        }
        self.next = now + 1.0;
        if !s.connected() {
            self.connected = false;
            self.progress_at = now;
            return;
        }
        if !self.connected {
            self.available_serial = s.decoded_available_serial;
            self.sampled_at = now;
        }
        if !self.connected || s.video_frame_serial != self.serial {
            self.progress_at = now;
            self.serial = s.video_frame_serial;
        }
        self.connected = true;
        if !s.pipeline_stats_ready {
            return;
        }
        let d = s.decode_stats;
        let sample = Sample {
            second: (now - self.start).max(0.0) as u64,
            input_gap_ms: d.window_submit_gap_ms,
            assembly_gap_ms: d.window_assembly_gap_ms,
            input_fps: finite(s.stats.frames_per_second),
            decoded_available_fps: if now > self.sampled_at && self.connected {
                Some(
                    s.decoded_available_serial
                        .saturating_sub(self.available_serial) as f64
                        / (now - self.sampled_at),
                )
            } else {
                None
            },
            delivered_fps: finite(d.decoded_frames_per_second),
            queue_wait_ms: finite(d.queue_wait.avg_ms),
            decode_call_ms: finite(d.decode_call.avg_ms),
            packet_assembly_ms: (d.packet_assembly.samples > 0)
                .then(|| finite(d.packet_assembly.avg_ms)),
            packet_assembly_max_ms: (d.packet_assembly.samples > 0)
                .then(|| finite(d.packet_assembly.max_ms)),
            ordered_wait_ms: (d.ordered_wait.samples > 0).then(|| finite(d.ordered_wait.avg_ms)),
            ordered_wait_max_ms: (d.ordered_wait.samples > 0)
                .then(|| finite(d.ordered_wait.max_ms)),
            packets_missing: s.video_stats.lost_packets,
            nack_requests: s.video_stats.nacks,
            incomplete_frames: s.video_stats.dropped,
            queue_drops: d.dropped_full,
            decode_errors: d.decode_errors,
            pacer_input_drops: s.pacer_input_drops,
            pacer_evictions: s.pacer_evictions,
            gpu_execution_ms: measured(s.gpu_ms),
            frame_age_ms: measured(s.frame_age_ms),
            render_completion_upper_bound_ms: measured(s.present_ms),
            battery_percent: platform.and_then(|p| p.battery.as_ref()).map(|b| b.percent),
            battery_power_sensor_watts: platform
                .and_then(|p| p.battery.as_ref())
                .and_then(|b| b.power_watts)
                .and_then(|w| measured(f64::from(w))),
            ac_online: platform
                .and_then(|p| p.battery.as_ref())
                .and_then(|b| b.ac_online),
            wifi_signal_percent: platform
                .and_then(|p| p.network.as_ref())
                .and_then(|n| n.signal_percent),
            observed_ap_changes: platform.map(|p| p.wifi_history.access_point_changes),
            observed_ipv4_changes: platform.map(|p| p.wifi_history.ipv4_changes),
            rtt_ms: (s.stats.round_trip_time_ms.is_finite() && s.stats.round_trip_time_ms > 0.0)
                .then_some(s.stats.round_trip_time_ms),
            network_interarrival_jitter_ms: s
                .video_stats
                .network_jitter_us
                .map(|us| f64::from(us) / 1000.0),
        };
        self.available_serial = s.decoded_available_serial;
        self.sampled_at = now;
        let r = self.report.as_mut().expect("due requires a report");
        r.audio_health = s.audio_health;
        r.presentation = s.presentation;
        r.system_load = platform.map(|p| p.load);
        r.keyframe_recovery = Some(KeyframeRecovery {
            requests_enqueued: d.keyframe_requests,
            observed_total_wait_ms: d.keyframe_wait_total_ms,
            observed_current_wait_ms: d.keyframe_wait_current_ms,
        });
        if r.timestamp_pacing.is_some() {
            r.timestamp_pacing = Some(s.timestamp_pacing_stats);
        }
        if let Some(recovery) = &mut r.network_recovery {
            recovery.incomplete_frame_window = d.recovery_window;
            recovery.arrivals_after_nack = s.video_stats.arrivals_after_nack;
            recovery.after_nack_delay_sum_ms = s.video_stats.after_nack_delay_sum_ms;
            recovery.after_nack_delay_max_ms = s.video_stats.after_nack_delay_max_ms;
        }
        r.last_output_timing = s.output_timing.decoded.silence_ms.map(|_| s.output_timing);
        r.last_mailbox_counts = s
            .mailbox_stats
            .map(crate::output_timing::MailboxCounts::from);
        r.last_assembled = d.last_assembled;
        r.last_recorded_input = d.last_decode_input.map(InputTrace::from);
        r.input_source =
            (s.input_source.samples > 0 || s.input_source.active).then_some(s.input_source);
        r.input_path = s.input_path;
        r.startup_history = s.startup_history.attempts[0].map(|_| s.startup_history);
        r.startup_preparation = s.startup_preparation;
        r.startup_requested_size = s.requested_size;
        r.decoded_size = s.decoded_size;
        r.local_output_height = (s.output_height > 0).then_some(s.output_height);
        r.width = s.resolution_width();
        r.height = s.resolution_height();
        let new_window = d.window_id != self.last_window;
        self.last_window = d.window_id;
        // A continuing freeze is observable without waiting for a new frame. It is
        // mailbox delivery progress (after pacing), not display feedback. Ignore first-frame startup.
        let stalled = self.serial > 0 && now - self.progress_at >= 1.0;
        if (new_window && sample.input_gap_ms >= r.threshold_ms) || stalled {
            let previous = self.previous.as_ref();
            let frame_ms = 1000.0 / f64::from(r.requested_fps.clamp(1, 240));
            let gpu = s.output_timing.gpu_prepared;
            let mut contributors = [
                previous
                    .is_some_and(|old| sample.decode_errors > old.decode_errors)
                    .then_some(Evidence::DecoderRejectedData),
                previous
                    .is_some_and(|old| sample.queue_drops > old.queue_drops)
                    .then_some(Evidence::DecoderQueueOverflow),
                previous
                    .is_some_and(|old| sample.pacer_input_drops > old.pacer_input_drops)
                    .then_some(Evidence::PacerInputOverflow),
                previous
                    .is_some_and(|old| {
                        sample.packets_missing > old.packets_missing
                            || sample.nack_requests > old.nack_requests
                            || sample.incomplete_frames > old.incomplete_frames
                    })
                    .then_some(Evidence::PacketRecovery),
                (gpu.silence_ms.is_some_and(|ms| ms <= 1000)
                    && gpu
                        .work
                        .is_some_and(|work| work.samples > 0 && work.max_ms >= frame_ms))
                .then_some(Evidence::GpuPreparationBudget),
                platform
                    .is_some_and(|p| {
                        p.load
                            .system_cpu_busy_percent
                            .is_some_and(|percent| percent >= 95.0)
                            && p.load
                                .cpu_pressure_some_avg10_percent
                                .is_some_and(|percent| percent >= 10.0)
                    })
                    .then_some(Evidence::SystemCpuPressure),
            ]
            .into_iter()
            .flatten();
            let evidence = contributors.next().unwrap_or(Evidence::Unknown);
            let secondary_evidence = contributors.next();
            let confidence = if evidence == Evidence::Unknown {
                Confidence::ObservationOnly
            } else {
                Confidence::PossibleContribution
            };
            push_event(
                r,
                Event {
                    second: sample.second,
                    observation: if stalled {
                        Observation::MailboxDeliveryGap
                    } else {
                        Observation::DecoderInputInterval
                    },
                    gap_ms: if stalled {
                        ((now - self.progress_at) * 1000.0) as u64
                    } else {
                        sample.input_gap_ms
                    },
                    evidence,
                    confidence,
                    severity: None,
                    secondary_evidence,
                },
            );
            self.capture_until = now + 3.0;
        }
        if r.samples.len() == SAMPLES {
            r.samples.pop_front();
        }
        r.samples.push_back(sample.clone());
        self.previous = Some(sample);
        if self.capture_until > 0.0 && now >= self.capture_until {
            self.captured = Some(r.clone());
            self.capture_until = 0.0;
        }
    }

    pub fn snapshot(&self) -> Option<StutterReport> {
        if self.capture_until == 0.0 && self.captured.is_some() {
            self.captured.clone()
        } else {
            self.report.clone()
        }
    }
    pub fn report(&self) -> Option<&StutterReport> {
        self.report.as_ref()
    }
    pub fn finish(&mut self) -> Option<StutterReport> {
        let report = if self.capture_until == 0.0 && self.captured.is_some() {
            self.captured.take()
        } else {
            self.report.take().filter(|r| r.total_events > 0)
        };
        *self = Self::default();
        report
    }
}

fn push_event(r: &mut StutterReport, mut event: Event) {
    event.severity = Some(if matches!(event.observation, Observation::UserMarker) {
        SeverityBand::UserMarker
    } else {
        severity_band(event.gap_ms, r.requested_fps)
    });
    r.total_events = r.total_events.saturating_add(1);
    if r.events.len() == EVENTS {
        r.events.pop_front();
    }
    r.events.push_back(event);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_proto::streaming_types::StreamLifecycleState;
    #[test]
    fn concurrent_packet_recovery_is_not_hidden_by_decoder_queue_pressure() {
        let mut monitor = Monitor::default();
        monitor.begin(0.0, "0.1.42", true, 50, 60);
        let mut stream = StreamSnapshot {
            lifecycle: StreamLifecycleState::Connected,
            pipeline_stats_ready: true,
            video_frame_serial: 1,
            ..Default::default()
        };
        stream.decode_stats.window_id = 1;
        monitor.observe(0.0, &stream);
        stream.video_frame_serial = 2;
        stream.decode_stats.window_id = 2;
        stream.decode_stats.window_submit_gap_ms = 100;
        stream.decode_stats.dropped_full = 1;
        stream.video_stats.lost_packets = 1;
        monitor.observe(1.0, &stream);
        let report = monitor.snapshot().unwrap();
        let event = report.events.back().unwrap();
        assert_eq!(event.evidence, Evidence::DecoderQueueOverflow);
        assert_eq!(event.secondary_evidence, Some(Evidence::PacketRecovery));
    }
    #[test]
    fn severity_bands_are_cadence_relative_and_do_not_claim_display_measurements() {
        for (gap, expected) in [
            (34, SeverityBand::MinorInterval),
            (50, SeverityBand::MicrostutterRange),
            (100, SeverityBand::SignificantGap),
            (250, SeverityBand::ShortFreezeRange),
            (1000, SeverityBand::ExtendedFreezeRange),
        ] {
            assert_eq!(severity_band(gap, 60), expected);
            assert_eq!(severity_band(gap * 2, 30), expected);
        }
        assert_eq!(severity_band(1000, 1), SeverityBand::MinorInterval);
        let mut monitor = Monitor::default();
        monitor.begin(0.0, "0.1.42", true, 50, 60);
        monitor.mark(1.0);
        assert_eq!(
            monitor.snapshot().unwrap().events[0].severity,
            Some(SeverityBand::UserMarker)
        );
    }
    #[test]
    fn bounds_history_and_does_not_blame_wifi_for_local_overflow() {
        let mut m = Monitor::default();
        m.begin(0.0, "0.1.27", true, 50, 60);
        let mut s = StreamSnapshot {
            lifecycle: StreamLifecycleState::Connected,
            pipeline_stats_ready: true,
            ..Default::default()
        };
        for i in 0..100 {
            s.video_frame_serial = i + 1;
            s.decode_stats.window_id = i + 1;
            s.decode_stats.window_submit_gap_ms = if i == 0 { 16 } else { 100 };
            s.decode_stats.dropped_full = i as u32;
            m.observe(i as f64, &s);
        }
        let r = m.finish().unwrap();
        assert_eq!(r.samples.len(), SAMPLES);
        assert_eq!(r.events.len(), EVENTS);
        assert_eq!(
            r.events.back().unwrap().evidence,
            Evidence::DecoderQueueOverflow
        );
        let text = r.markdown().unwrap();
        assert!(text.len() < 33_000);
        assert!(!text.contains("title_id") && !text.contains("bssid"));
    }

    #[test]
    fn full_timing_report_remains_bounded_and_old_reports_stay_readable() {
        let mut monitor = Monitor::default();
        monitor.begin(0.0, "0.1.31", true, 50, 60);
        let mut stream = StreamSnapshot {
            lifecycle: StreamLifecycleState::Connected,
            pipeline_stats_ready: true,
            ..Default::default()
        };
        for second in 0..100 {
            stream.video_frame_serial = second + 1;
            stream.decode_stats.window_id = second + 1;
            stream.decode_stats.window_submit_gap_ms = 100;
            monitor.observe(second as f64, &stream);
        }
        let mut report = monitor.finish().unwrap();
        let source = nexus_proto::video_jitter::AccessUnitTiming {
            rtp_timestamp: u32::MAX,
            first_packet_ms: 12345678,
            complete_ms: 12345690,
            emitted_ms: 12345700,
        };
        report.last_assembled = Some(source);
        report.last_recorded_input = Some(InputTrace {
            source,
            decoder_generation: 10,
            queue_wait_us: 12345,
            decode_call_us: 6789,
        });
        for sample in &mut report.samples {
            sample.input_fps = 59.12345678912345;
            sample.decoded_available_fps = Some(59.12345678912345);
            sample.delivered_fps = 59.12345678912345;
            sample.queue_wait_ms = 1.12345678912345;
            sample.decode_call_ms = 2.12345678912345;
            sample.packet_assembly_ms = Some(12.12345678912345);
            sample.packet_assembly_max_ms = Some(31.12345678912345);
            sample.ordered_wait_ms = Some(2.12345678912345);
            sample.ordered_wait_max_ms = Some(10.12345678912345);
            sample.rtt_ms = Some(17.12345678912345);
            sample.gpu_execution_ms = Some(2.12345678912345);
            sample.frame_age_ms = Some(20.12345678912345);
            sample.render_completion_upper_bound_ms = Some(22.12345678912345);
            sample.battery_percent = Some(75);
            sample.battery_power_sensor_watts = Some(10.12345678912345);
            sample.ac_online = Some(false);
            sample.wifi_signal_percent = Some(80);
            sample.observed_ap_changes = Some(1);
            sample.observed_ipv4_changes = Some(1);
        }
        let stage = crate::output_timing::StageStats {
            mapped_outputs: u64::MAX,
            unmapped_outputs: u64::MAX,
            last_source: Some(crate::output_timing::SourceTrace {
                input_id: 1,
                generation: u32::MAX,
                rtp_timestamp: u32::MAX,
                first_packet_ms: u64::MAX,
                complete_ms: u64::MAX,
                emitted_ms: u64::MAX,
            }),
            intervals: 256,
            avg_ms: 16.667,
            p50_ms: 16.667,
            p95_ms: 30.0,
            p99_ms: 33.334,
            max_ms: 50.0,
            fps: Some(59.12345678912345),
            silence_ms: Some(1000),
            work: Some(crate::output_timing::WorkStats {
                samples: 60,
                avg_ms: 1.1,
                max_ms: 2.2,
            }),
        };
        report.last_output_timing = Some(crate::output_timing::OutputStats {
            launch_to_first_recorded_publication_ms: Some(u64::MAX),
            decoded: stage,
            paced: stage,
            published: stage,
            consumed: stage,
            gpu_prepared: stage,
            rtp_clock: Some(crate::rtp_clock::ClockStats {
                nominal_rate_hz: 90_000,
                known_observations: u64::MAX,
                missing_source: u64::MAX,
                repeated_timestamps: u64::MAX,
                repeated_inputs: u64::MAX,
                reordered: u64::MAX,
                discontinuity_candidates: u64::MAX,
                discontinuity_resets: u64::MAX,
                generation_resets: u64::MAX,
                idle_resets: u64::MAX,
                phase_reanchors: u64::MAX,
                arithmetic_reanchors: u64::MAX,
                backwards_observations: u64::MAX,
                rebases: u64::MAX,
                last_event: Some(crate::rtp_clock::ClockEvent::Forward),
                last_step_ms: Some(16.667),
                max_step_ms: Some(415.12345678912345),
                last_phase_ms: Some(23.12345678912345),
                max_abs_phase_ms: Some(99.12345678912345),
            }),
            omitted: u64::MAX,
        });
        report.input_source = Some(crate::state::InputSourceStats {
            active: true,
            focused: true,
            connected: true,
            samples: u64::MAX,
            button_samples: u64::MAX,
            physical_a_samples: u64::MAX,
            filtered_a_samples: u64::MAX,
            queued_a_samples: u64::MAX,
        });
        report.input_path = Some(nexus_stream::orchestrator::InputPathStats {
            control_open: true,
            input_open: true,
            message_ready: true,
            authorization_started: true,
            flush_running: true,
            enqueue_successes: u64::MAX,
            enqueue_failures: u64::MAX,
        });
        report.startup_history = Some(nexus_stream::startup::History {
            attempts: [Some(nexus_stream::startup::Attempt {
                number: u32::MAX,
                stages_ms: [Some(u64::MAX); nexus_stream::startup::STAGES],
                ended_ms: Some(u64::MAX),
                outcome: nexus_stream::startup::Outcome::Retrying,
            }); nexus_stream::startup::RETAINED_ATTEMPTS],
            omitted_attempts: u64::MAX,
        });
        report.startup_requested_size = Some((u32::MAX, u32::MAX));
        report.decoded_size = Some((u32::MAX, u32::MAX));
        report.local_output_height = Some(u32::MAX);
        report.startup_preparation = Some(nexus_stream::startup::Preparation {
            elapsed_ms: Some(u64::MAX),
            outcome: nexus_stream::startup::PreparationOutcome::Ready,
        });
        report.network_recovery = Some(NetworkRecovery {
            adaptive_requested: true,
            bitrate_ceiling_kbps: u32::MAX,
            incomplete_frame_window: Some(nexus_proto::video_jitter::RecoveryWindow {
                hold_ms: 240,
                renack_ms: 80,
            }),
            arrivals_after_nack: u32::MAX,
            after_nack_delay_sum_ms: u64::MAX,
            after_nack_delay_max_ms: u64::MAX,
        });
        report.timestamp_pacing = Some(crate::timestamp_pacer::Stats {
            evictions: u64::MAX,
            late_arrivals: u64::MAX,
            missed_release_deadlines: u64::MAX,
            missing_source: u64::MAX,
            resets: u64::MAX,
            buffer_increases: u64::MAX,
            buffer_decreases: u64::MAX,
            target_frames: 2,
            early_reanchors: u64::MAX,
        });
        report.audio_health = Some(crate::state::AudioHealth {
            underrun_samples: u64::MAX,
            dropped_chunks: u64::MAX,
        });
        report.system_load = Some(nexus_platform::load::Load {
            system_cpu_busy_percent: Some(99.12345678912345),
            amd_gpu_busy_percent: Some(100),
            cpu_pressure_some_avg10_percent: Some(99.12345678912345),
            highest_thermal_zone_celsius: Some(99.12345678912345),
        });
        report.presentation = Some(crate::presentation::Snapshot {
            requested: Some(crate::presentation::Mode::AutoNoVsync),
            configured: Some(crate::presentation::Mode::Mailbox),
            ui_queue_submissions: u64::MAX,
            ui_present_requests: u64::MAX,
            configured_frame_latency: Some(2),
            ui_submission_fps: Some(59.12345678912345),
            ui_present_request_fps: Some(59.12345678912345),
            max_submit_interval_ms: Some(415.12345678912345),
            max_present_request_interval_ms: Some(415.12345678912345),
            max_cpu_submit_ms: 2.12345678912345,
            max_cpu_present_request_ms: 2.12345678912345,
            supported_mask: u8::MAX,
            actual_presented_fps: None,
        });
        report.keyframe_recovery = Some(KeyframeRecovery {
            requests_enqueued: u64::MAX,
            observed_total_wait_ms: u64::MAX,
            observed_current_wait_ms: u64::MAX,
        });
        for event in &mut report.events {
            event.secondary_evidence = Some(Evidence::SystemCpuPressure);
        }
        report.last_mailbox_counts = Some(crate::output_timing::MailboxCounts {
            published: u64::MAX,
            consumed: u64::MAX,
            overwritten: u64::MAX,
            cleared_unread: u64::MAX,
            stale_rejected: u64::MAX,
            stale_render_skipped: u64::MAX,
        });
        assert_eq!(report.samples.len(), SAMPLES);
        assert_eq!(report.events.len(), EVENTS);
        let text = report.markdown().unwrap_or_else(|error| {
            panic!(
                "{error}: {} pretty / {} compact JSON bytes",
                serde_json::to_string_pretty(&report).unwrap().len(),
                serde_json::to_string(&report).unwrap().len()
            )
        });
        assert!(text.len() < 33_000);
        let encoded = text
            .split("```json\n")
            .nth(1)
            .unwrap()
            .split("\n```")
            .next()
            .unwrap();
        let bounded: StutterReport = serde_json::from_str(encoded).unwrap();
        assert_eq!(bounded.samples.len(), SAMPLES);
        assert_eq!(bounded.events.len(), EVENTS);
        assert_eq!(bounded.input_path, report.input_path);
        assert_eq!(bounded.input_source, report.input_source);
        assert_eq!(bounded.last_mailbox_counts.unwrap().published, u64::MAX);
        assert_eq!(bounded.samples[0].input_fps, 59.123);
        assert_eq!(
            report.samples[0].input_fps, 59.12345678912345,
            "encoding must not mutate the source snapshot"
        );
        let kept = bounded
            .startup_history
            .unwrap()
            .attempts
            .into_iter()
            .flatten()
            .count();
        assert!(kept > 0 && kept < nexus_stream::startup::RETAINED_ATTEMPTS);
        assert_eq!(
            report
                .startup_history
                .unwrap()
                .attempts
                .into_iter()
                .flatten()
                .count(),
            nexus_stream::startup::RETAINED_ATTEMPTS
        );
        let mut old = serde_json::to_value(&report).unwrap();
        let fields = old.as_object_mut().unwrap();
        fields.remove("startup_history");
        fields.remove("input_source");
        fields.remove("input_path");
        fields.remove("startup_requested_size");
        fields.remove("decoded_size");
        fields.remove("local_output_height");
        fields.remove("last_assembled");
        fields.remove("last_recorded_input");
        fields.remove("last_output_timing");
        fields.remove("last_mailbox_counts");
        for sample in fields.get_mut("samples").unwrap().as_array_mut().unwrap() {
            for name in [
                "pacer_evictions",
                "packet_assembly_ms",
                "packet_assembly_max_ms",
                "ordered_wait_ms",
                "ordered_wait_max_ms",
            ] {
                sample.as_object_mut().unwrap().remove(name);
            }
        }
        let migrated: StutterReport = serde_json::from_value(old).unwrap();
        assert!(migrated.last_recorded_input.is_none());
        assert!(migrated.startup_history.is_none());
        assert!(migrated.last_output_timing.is_none());
        assert!(migrated.last_mailbox_counts.is_none());
        assert!(
            migrated.samples[0].packet_assembly_ms.is_none(),
            "unknown old measurements must not become zero"
        );
    }

    #[test]
    fn unchanged_window_does_not_repeat_an_old_gap_and_markers_work() {
        let mut m = Monitor::default();
        m.begin(0.0, "test", false, 50, 60);
        let mut s = StreamSnapshot {
            lifecycle: StreamLifecycleState::Connected,
            pipeline_stats_ready: true,
            ..Default::default()
        };
        s.decode_stats.window_id = 1;
        s.decode_stats.window_submit_gap_ms = 100;
        s.video_frame_serial = 1;
        m.observe(0.0, &s);
        s.video_frame_serial = 2;
        m.observe(1.0, &s);
        assert_eq!(m.report().unwrap().events.len(), 1);
        m.mark(1.5);
        assert_eq!(
            m.finish().unwrap().events.back().unwrap().evidence,
            Evidence::UserMarked
        );
        assert!(m.finish().is_none());
    }

    #[test]
    fn preserves_pre_and_post_event_context_through_a_long_healthy_tail() {
        let mut m = Monitor::default();
        m.begin(0.0, "0.1.27", true, 50, 60);
        let mut s = StreamSnapshot {
            lifecycle: StreamLifecycleState::Connected,
            pipeline_stats_ready: true,
            ..Default::default()
        };
        s.title_id = "private-game-id".into();
        s.error = "Bearer private-secret".into();
        for second in 0..100 {
            s.video_frame_serial = second + 1;
            s.decoded_available_serial = second * 60;
            s.decode_stats.window_id = second + 1;
            s.decode_stats.window_submit_gap_ms = if second == 5 { 100 } else { 16 };
            m.observe(second as f64, &s);
        }
        let mut r = m.finish().unwrap();
        assert_eq!(r.total_events, 1);
        assert_eq!(r.samples.front().unwrap().second, 0);
        assert_eq!(r.samples.back().unwrap().second, 8);
        assert_eq!(r.samples.back().unwrap().decoded_available_fps, Some(60.0));
        let json = r.markdown().unwrap();
        assert!(!json.contains("private-game-id") && !json.contains("private-secret"));
        r.version = "Bearer secret".into();
        assert!(r.markdown().is_err());
    }
}
