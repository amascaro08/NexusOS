// NexusOS — GPL-3.0-only.
//! Writes a log line for every stutter the 1 Hz stutter monitor sees, and for every
//! second the screen itself stopped updating, with what the device was doing at that
//! moment: which of NexusOS's threads used the CPU, how fast the CPU and GPU were
//! clocked, frame arrival, decode time and network losses, beside the second before.
//! The first seconds after the first picture are logged too, stutter or not.
//!
//! Everything here is read once a second on the UI thread, so it stays cheap: the
//! per-thread CPU read is one small `/proc` file per thread, and clocks are read only
//! when a line is written (the GPU clock file asks the firmware).

use std::time::Instant;

use nexus_platform::SysRoot;
use nexus_platform::status::StatusSnapshot;
use nexus_platform::thread_cpu;

use crate::presentation::Window;
use crate::state::StreamSnapshot;
use crate::stutter::{Sample, StutterReport};

const LOG: &str = "Stutter";
/// Seconds after the first picture that are logged every second.
const OPENING_SECONDS: u32 = 10;
/// Stutter lines per stream before the log goes quiet (a summary still follows).
const MAX_LINES: u32 = 150;
/// How many of the busiest threads each line names.
const THREADS: usize = 5;

/// One second of observations, kept so the next line can show the second before it.
#[derive(Debug, Clone, Default)]
struct Second {
    summary: String,
}

pub struct StutterLog {
    root: SysRoot,
    ticks_per_second: u64,
    active: bool,
    first_picture: bool,
    opening_left: u32,
    threads: Option<(Instant, thread_cpu::Sample)>,
    ui_count: u64,
    seen_events: u64,
    previous: Option<Second>,
    lines: u32,
    stutters: u32,
    screen_gaps: u32,
    worst_screen_gap_ms: f64,
    /// Minutes into the stream when the worst screen gap happened.
    worst_screen_gap_min: f64,
    started: Option<Instant>,
    /// System-wide UDP receive-buffer drops at the last second, and this stream's total.
    udp_drops: Option<u64>,
    udp_drops_total: u64,
    /// Packets discarded inside the WebRTC stack (track queue full) at the last second,
    /// and this stream's total.
    app_drops: u64,
    app_drops_total: u64,
    /// Network packets reported lost and resends asked for, over the stream.
    lost_total: u64,
    resends_total: u64,
    /// Stutter seconds that came with lost or dropped packets.
    stutters_with_loss: u32,
    /// The busiest threads in the most recent stutter second.
    stutter_threads: String,
    /// The check shown in Settings after the last stream ended.
    last: Option<String>,
    /// What asked egui for a redraw this second (file:line), and how often.
    redraws: std::collections::HashMap<String, u32>,
    /// Presents skipped by video pacing, at the last second.
    skipped_presents: u64,
}

impl Default for StutterLog {
    fn default() -> Self {
        Self {
            root: SysRoot::default(),
            ticks_per_second: thread_cpu::ticks_per_second(),
            active: false,
            first_picture: false,
            opening_left: OPENING_SECONDS,
            threads: None,
            ui_count: 0,
            seen_events: 0,
            previous: None,
            lines: 0,
            stutters: 0,
            screen_gaps: 0,
            worst_screen_gap_ms: 0.0,
            worst_screen_gap_min: 0.0,
            started: None,
            udp_drops: None,
            udp_drops_total: 0,
            app_drops: 0,
            app_drops_total: 0,
            lost_total: 0,
            resends_total: 0,
            stutters_with_loss: 0,
            stutter_threads: String::new(),
            last: None,
            redraws: std::collections::HashMap::new(),
            skipped_presents: 0,
        }
    }
}

/// What one second looked like, written as plain words for the log.
#[derive(Debug, Clone, Default)]
pub struct Observed<'a> {
    pub ui: Window,
    pub expected_fps: i32,
    pub busiest: &'a [(String, f64)],
    pub sample: Option<&'a Sample>,
    pub before: Option<&'a Sample>,
    pub decode_avg_ms: f64,
    pub decode_max_ms: f64,
    pub bitrate_kbps: i32,
    pub cpu_busy_percent: Option<f64>,
    pub gpu_busy_percent: Option<u8>,
    pub thermal_celsius: Option<f64>,
    pub wifi_signal_percent: Option<u8>,
    /// Packets the kernel dropped this second because a receive buffer was full.
    pub buffer_drops: Option<u64>,
    /// Packets that arrived but were discarded inside the app this second (queue full).
    pub app_drops: u64,
}

/// One line describing a second.
pub fn describe(o: &Observed<'_>) -> String {
    let mut parts = vec![format!(
        "screen {} frames (expected {}), longest gap {:.0} ms, longest UI frame {:.1} ms",
        o.ui.frames, o.expected_fps, o.ui.max_gap_ms, o.ui.max_cpu_ms
    )];
    if let Some(s) = o.sample {
        let lost = o
            .before
            .map_or(0, |b| s.packets_missing.saturating_sub(b.packets_missing));
        let nacks = o
            .before
            .map_or(0, |b| s.nack_requests.saturating_sub(b.nack_requests));
        let incomplete = o.before.map_or(0, |b| {
            s.incomplete_frames.saturating_sub(b.incomplete_frames)
        });
        parts.push(format!(
            "video in {:.0} fps, longest arrival gap {} ms, decoded {:.0} fps",
            s.input_fps, s.input_gap_ms, s.delivered_fps
        ));
        parts.push(format!(
            "decode {:.1} ms avg / {:.1} ms max, queue wait {:.1} ms",
            o.decode_avg_ms, o.decode_max_ms, s.queue_wait_ms
        ));
        let mut network = format!(
            "network {} packets lost, {} resend asks, {} broken frames",
            lost, nacks, incomplete
        );
        if let Some(rtt) = s.rtt_ms {
            network.push_str(&format!(", ping {rtt:.0} ms"));
        }
        if let Some(jitter) = s.network_interarrival_jitter_ms {
            network.push_str(&format!(", jitter {jitter:.1} ms"));
        }
        if o.bitrate_kbps > 0 {
            network.push_str(&format!(", {:.1} Mbps", f64::from(o.bitrate_kbps) / 1000.0));
        }
        if let Some(signal) = o.wifi_signal_percent {
            network.push_str(&format!(", Wi-Fi signal {signal}%"));
        }
        parts.push(network);
    }
    if let Some(drops) = o.buffer_drops.filter(|d| *d > 0) {
        parts.push(format!("{drops} packets dropped by a full receive buffer"));
    }
    if o.app_drops > 0 {
        parts.push(format!(
            "{} packets dropped inside the app (queue full)",
            o.app_drops
        ));
    }
    let mut system = String::from("system");
    if let Some(cpu) = o.cpu_busy_percent {
        system.push_str(&format!(" CPU {cpu:.0}%"));
    }
    if let Some(gpu) = o.gpu_busy_percent {
        system.push_str(&format!(" GPU {gpu}%"));
    }
    if let Some(t) = o.thermal_celsius {
        system.push_str(&format!(" {t:.0}°C"));
    }
    if system.len() > "system".len() {
        parts.push(format!("{system} (5 s sample)"));
    }
    if !o.busiest.is_empty() {
        parts.push(format!(
            "threads {}",
            o.busiest
                .iter()
                .take(THREADS)
                .map(|(name, percent)| format!("{name} {percent:.0}%"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    parts.join("; ")
}

impl StutterLog {
    /// Call once a second while a stream view is open, after the stutter monitor
    /// observed the same second.
    pub fn second(
        &mut self,
        report: Option<&StutterReport>,
        stream: &StreamSnapshot,
        platform: Option<&StatusSnapshot>,
        presentation: &crate::presentation::Monitor,
        expected_fps: i32,
    ) {
        let now = Instant::now();
        let (ui_count, ui) = presentation.take_window(self.ui_count);
        if !self.active {
            *self = Self {
                active: true,
                started: Some(now),
                ui_count,
                seen_events: report.map_or(0, |r| r.total_events),
                last: self.last.take(),
                ..Self::default()
            };
            self.threads = Some((now, thread_cpu::Sample::now(&self.root)));
            self.udp_drops = nexus_platform::network::udp_receive_buffer_drops(&self.root);
            self.app_drops = nexus_webrtc::packets_discarded_in_app();
            return;
        }
        let udp_drops = nexus_platform::network::udp_receive_buffer_drops(&self.root);
        let buffer_drops = match (self.udp_drops, udp_drops) {
            (Some(before), Some(now)) => Some(now.saturating_sub(before)),
            _ => None,
        };
        self.udp_drops = udp_drops.or(self.udp_drops);
        self.udp_drops_total += buffer_drops.unwrap_or(0);
        let app_now = nexus_webrtc::packets_discarded_in_app();
        let app_drops = app_now.saturating_sub(self.app_drops);
        self.app_drops = app_now;
        self.app_drops_total += app_drops;
        self.ui_count = ui_count;
        let threads = thread_cpu::Sample::now(&self.root);
        let busiest = self
            .threads
            .as_ref()
            .map(|(at, earlier)| {
                threads.busiest_since(
                    earlier,
                    now.saturating_duration_since(*at).as_secs_f64(),
                    self.ticks_per_second,
                )
            })
            .unwrap_or_default();
        self.threads = Some((now, threads));

        let samples = report.map(|r| &r.samples);
        let sample = samples.and_then(|s| s.back());
        let before = samples.and_then(|s| s.len().checked_sub(2).and_then(|i| s.get(i)));
        let (lost, resends) = match (sample, before) {
            (Some(s), Some(b)) => (
                u64::from(s.packets_missing.saturating_sub(b.packets_missing)),
                u64::from(s.nack_requests.saturating_sub(b.nack_requests)),
            ),
            _ => (0, 0),
        };
        self.lost_total += lost;
        self.resends_total += resends;
        let load = platform.map(|p| p.load);
        let observed = Observed {
            ui,
            expected_fps,
            busiest: &busiest,
            sample,
            before,
            decode_avg_ms: stream.decode_ms_avg,
            decode_max_ms: stream.decode_ms_max,
            bitrate_kbps: stream.stats.bitrate_kbps,
            cpu_busy_percent: load.and_then(|l| l.system_cpu_busy_percent),
            gpu_busy_percent: load.and_then(|l| l.amd_gpu_busy_percent),
            thermal_celsius: load.and_then(|l| l.highest_thermal_zone_celsius),
            wifi_signal_percent: platform
                .and_then(|p| p.network.as_ref())
                .and_then(|n| n.signal_percent),
            buffer_drops,
            app_drops,
        };
        let mut summary = describe(&observed);
        let cushion = stream.timestamp_pacing_stats.target_frames;
        if cushion > 2 {
            summary.push_str(&format!("; Wi-Fi cushion {cushion} frames"));
        }
        let skipped = presentation.skipped_presents();
        let skipped_now = skipped.saturating_sub(self.skipped_presents);
        self.skipped_presents = skipped;
        let redraws = top_redraws(&std::mem::take(&mut self.redraws), 3);
        if !redraws.is_empty() || skipped_now > 0 {
            summary.push_str(&format!(
                "; redraws asked by {}; {skipped_now} skipped by video pacing",
                if redraws.is_empty() {
                    "nothing"
                } else {
                    redraws.as_str()
                }
            ));
        }

        let total_events = report.map_or(self.seen_events, |r| r.total_events);
        let new_events = total_events.saturating_sub(self.seen_events);
        self.seen_events = total_events;
        let threshold_ms = report.map_or(50, |r| r.threshold_ms) as f64;
        let picture = stream.video_frame_serial > 0;
        // A screen gap only counts once pictures flow; menus and loading pause the UI.
        let screen_gap = picture && stream.connected() && ui.max_gap_ms >= threshold_ms;
        if screen_gap {
            self.screen_gaps += 1;
            if ui.max_gap_ms > self.worst_screen_gap_ms {
                self.worst_screen_gap_ms = ui.max_gap_ms;
                self.worst_screen_gap_min = self
                    .started
                    .map(|at| now.saturating_duration_since(at).as_secs_f64() / 60.0)
                    .unwrap_or_default();
            }
        }

        if picture && !self.first_picture {
            self.first_picture = true;
            let since = self
                .started
                .map(|at| now.saturating_duration_since(at).as_secs_f64())
                .unwrap_or_default();
            tracing::info!(target: LOG,
                "first picture about {since:.1} s after the stream view opened; logging the next {OPENING_SECONDS} s");
        }

        let dropped_here = buffer_drops.is_some_and(|d| d > 0) || app_drops > 0;
        let stutter = new_events > 0 || screen_gap || dropped_here;
        if stutter {
            self.stutters += 1;
            if lost > 0 || dropped_here {
                self.stutters_with_loss += 1;
            }
            self.stutter_threads = busiest
                .iter()
                .take(3)
                .map(|(name, percent)| format!("{name} {percent:.0}%"))
                .collect::<Vec<_>>()
                .join(", ");
        }
        if stutter && self.lines < MAX_LINES {
            self.lines += 1;
            let what = report
                .and_then(|r| r.events.back())
                .filter(|_| new_events > 0)
                .map(|e| {
                    format!(
                        "{:?} {} ms (evidence: {:?}{})",
                        e.observation,
                        e.gap_ms,
                        e.evidence,
                        e.secondary_evidence
                            .map(|s| format!(", {s:?}"))
                            .unwrap_or_default()
                    )
                })
                .unwrap_or_else(|| {
                    if screen_gap {
                        format!("screen stopped updating for {:.0} ms", ui.max_gap_ms)
                    } else {
                        "the kernel dropped stream packets because the receive buffer was full"
                            .to_owned()
                    }
                });
            let clocks = format!(
                "CPU {} MHz, GPU {} MHz",
                thread_cpu::cpu_mhz(&self.root).map_or("?".into(), |m| m.to_string()),
                thread_cpu::gpu_mhz(&self.root).map_or("?".into(), |m| m.to_string()),
            );
            let before = self
                .previous
                .as_ref()
                .map_or("not sampled", |p| p.summary.as_str());
            tracing::warn!(target: LOG,
                "stutter: {what}. This second: {summary}; {clocks}. Second before: {before}");
            if self.lines == MAX_LINES {
                tracing::info!(target: LOG, "{MAX_LINES} stutters logged; only the summary follows");
            }
        } else if self.first_picture && self.opening_left > 0 {
            self.opening_left -= 1;
            tracing::info!(target: LOG, "opening second: {summary}");
        }
        self.previous = Some(Second { summary });
    }

    /// Counts what asked for the next redraw (call once per UI frame while active).
    pub fn note_redraws(&mut self, causes: &[egui::RepaintCause]) {
        if self.redraws.len() > 64 {
            return;
        }
        for cause in causes {
            let file = cause.file.rsplit('/').next().unwrap_or(cause.file);
            *self
                .redraws
                .entry(format!("{file}:{}", cause.line))
                .or_default() += 1;
        }
    }

    /// The most likely cause of this stream's stutters, in plain words.
    pub fn likely_cause(&self) -> &'static str {
        if self.stutters == 0 {
            "no stutters seen"
        } else if self.app_drops_total > 0 {
            "this device received the video but the app dropped packets after a burst"
        } else if self.udp_drops_total > 0 {
            "this device dropped packets because the network receive buffer was full"
        } else if self.stutters_with_loss * 2 >= self.stutters {
            "packets lost on the way (Wi-Fi or the internet)"
        } else if self.screen_gaps * 2 >= self.stutters {
            "the app stopped updating the screen (this device, not the network)"
        } else {
            "video arrived late with nothing lost (a Wi-Fi pause)"
        }
    }

    /// A short check of the current or last stream for Settings → Diagnostics, meant to
    /// be photographed and sent. Measurements only: no names, addresses or accounts.
    pub fn check_text(&self) -> Option<String> {
        if !self.active {
            return self.last.clone();
        }
        let minutes = self
            .started
            .map(|at| at.elapsed().as_secs_f64() / 60.0)
            .unwrap_or_default();
        let mut lines = vec![
            format!(
                "{} {minutes:.0} min, {} seconds with a stutter",
                if self.active {
                    "This stream:"
                } else {
                    "Last stream:"
                },
                self.stutters
            ),
            format!("Likely cause: {}", self.likely_cause()),
            format!(
                "Lost on the network: {} packets ({} resend asks); dropped here, buffer full: {}, app queue full: {}",
                self.lost_total, self.resends_total, self.udp_drops_total, self.app_drops_total
            ),
            format!(
                "Screen stopped updating: {} times (worst {:.0} ms, {:.1} min in)",
                self.screen_gaps, self.worst_screen_gap_ms, self.worst_screen_gap_min
            ),
        ];
        if !self.stutter_threads.is_empty() {
            lines.push(format!(
                "Busiest at the last stutter: {}",
                self.stutter_threads
            ));
        }
        Some(lines.join("\n"))
    }

    /// Call when the stream view closes. Logs one summary line.
    pub fn finish(&mut self) {
        if !self.active {
            return;
        }
        let check = self
            .check_text()
            .map(|text| text.replacen("This stream:", "Last stream:", 1));
        let minutes = self
            .started
            .map(|at| at.elapsed().as_secs_f64() / 60.0)
            .unwrap_or_default();
        tracing::info!(target: LOG,
            "stream ended after {minutes:.1} min: {} seconds with a stutter, {} of them the screen itself stopping (worst {:.0} ms, {:.1} min in); {} packets dropped by a full receive buffer, {} inside the app",
            self.stutters, self.screen_gaps, self.worst_screen_gap_ms, self.worst_screen_gap_min, self.udp_drops_total, self.app_drops_total);
        tracing::info!(target: LOG, "likely cause: {}", self.likely_cause());
        *self = Self {
            last: check,
            ..Self::default()
        };
    }

    pub fn active(&self) -> bool {
        self.active
    }
}

/// The `n` most frequent redraw sources, as `file:line ×count`.
fn top_redraws(counts: &std::collections::HashMap<String, u32>, n: usize) -> String {
    let mut sorted: Vec<_> = counts.iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    sorted
        .into_iter()
        .take(n)
        .map(|(source, count)| format!("{source} ×{count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_redraw_sources_come_first() {
        let counts = std::collections::HashMap::from([
            ("stream_view.rs:1376".to_owned(), 40),
            ("mod.rs:501".to_owned(), 200),
            ("style.rs:231".to_owned(), 3),
        ]);
        assert_eq!(
            top_redraws(&counts, 2),
            "mod.rs:501 ×200, stream_view.rs:1376 ×40"
        );
    }

    fn sample(lost: u32, nacks: u32) -> Sample {
        serde_json::from_value(serde_json::json!({
            "second": 3, "input_gap_ms": 96, "assembly_gap_ms": 90, "input_fps": 52.0,
            "decoded_available_fps": null, "delivered_fps": 51.0, "queue_wait_ms": 0.4,
            "decode_call_ms": 3.1, "packets_missing": lost, "nack_requests": nacks,
            "incomplete_frames": 0, "queue_drops": 0, "decode_errors": 0,
            "pacer_input_drops": 0, "rtt_ms": 18.0, "gpu_execution_ms": null,
            "frame_age_ms": null, "render_completion_upper_bound_ms": null,
            "battery_percent": null, "battery_power_sensor_watts": null, "ac_online": null,
            "wifi_signal_percent": null, "observed_ap_changes": null,
            "observed_ipv4_changes": null
        }))
        .unwrap()
    }

    #[test]
    fn a_line_names_the_screen_the_video_the_network_and_the_threads() {
        let now = sample(12, 3);
        let before = sample(10, 1);
        let busiest = vec![("UI".to_owned(), 71.0), ("nexus-platform".to_owned(), 40.0)];
        let line = describe(&Observed {
            ui: Window {
                frames: 41,
                max_gap_ms: 180.0,
                max_cpu_ms: 150.2,
            },
            expected_fps: 60,
            busiest: &busiest,
            sample: Some(&now),
            before: Some(&before),
            decode_avg_ms: 3.0,
            decode_max_ms: 9.5,
            bitrate_kbps: 18_500,
            cpu_busy_percent: Some(35.0),
            gpu_busy_percent: Some(40),
            thermal_celsius: Some(61.0),
            wifi_signal_percent: Some(70),
            buffer_drops: Some(12),
            app_drops: 140,
        });
        assert!(
            line.contains("140 packets dropped inside the app (queue full)"),
            "{line}"
        );
        assert!(
            line.contains("screen 41 frames (expected 60), longest gap 180 ms"),
            "{line}"
        );
        assert!(line.contains("longest arrival gap 96 ms"), "{line}");
        assert!(line.contains("2 packets lost, 2 resend asks"), "{line}");
        assert!(line.contains("ping 18 ms"), "{line}");
        assert!(line.contains("18.5 Mbps"), "{line}");
        assert!(
            line.contains("12 packets dropped by a full receive buffer"),
            "{line}"
        );
        assert!(line.contains("system CPU 35% GPU 40% 61°C"), "{line}");
        assert!(
            line.ends_with("threads UI 71%, nexus-platform 40%"),
            "{line}"
        );
    }

    #[test]
    fn a_line_without_stream_numbers_still_reads() {
        let line = describe(&Observed {
            expected_fps: 60,
            ..Default::default()
        });
        assert_eq!(
            line,
            "screen 0 frames (expected 60), longest gap 0 ms, longest UI frame 0.0 ms"
        );
    }

    #[test]
    fn the_likely_cause_follows_the_evidence() {
        let mut log = StutterLog::default();
        assert_eq!(log.likely_cause(), "no stutters seen");
        log.stutters = 4;
        assert!(log.likely_cause().contains("nothing lost"));
        log.screen_gaps = 2;
        assert!(log.likely_cause().contains("stopped updating the screen"));
        log.stutters_with_loss = 3;
        assert!(log.likely_cause().contains("lost on the way"));
        log.udp_drops_total = 9;
        assert!(log.likely_cause().contains("receive buffer"));
        log.app_drops_total = 60;
        assert!(log.likely_cause().contains("app dropped packets"));
    }

    #[test]
    fn the_check_outlives_the_stream_and_names_it_the_last_one() {
        let mut log = StutterLog {
            active: true,
            started: Some(Instant::now()),
            stutters: 3,
            lost_total: 12,
            resends_total: 4,
            stutters_with_loss: 3,
            ..Default::default()
        };
        let live = log.check_text().unwrap();
        assert!(
            live.starts_with("This stream: 0 min, 3 seconds with a stutter"),
            "{live}"
        );
        log.finish();
        assert!(!log.active());
        let last = log.check_text().unwrap();
        assert!(last.starts_with("Last stream:"), "{last}");
        assert!(
            last.contains("Lost on the network: 12 packets (4 resend asks)"),
            "{last}"
        );
        assert!(
            last.contains("Likely cause: packets lost on the way"),
            "{last}"
        );
    }

    #[test]
    fn finishing_an_unstarted_log_is_quiet() {
        let mut log = StutterLog::default();
        log.finish();
        assert!(!log.active());
    }
}
