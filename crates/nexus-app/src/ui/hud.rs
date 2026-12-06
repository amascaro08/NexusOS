//! Port of qt/qml/StreamHUD.qml: the compact performance pill at the bottom of the stream
//! view (resolution and upscale label, frame rate, bitrate, colour-coded round trip, packet
//! loss) extended with the per-stage latency numbers PORTING_PLAN §4 asks for (decode,
//! GPU, frame age, jitter wait, present). The formatting lives in [`hud_items`] so it is
//! testable without a
//! window; [`StreamHud`] paints those items.

use std::cell::RefCell;
use std::collections::VecDeque;

use egui::{
    Color32, CornerRadius, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Vec2, WidgetInfo, pos2,
    vec2,
};

use crate::state::{StreamHandle, StreamSnapshot};
use crate::theme;

/// `implicitHeight: 34`.
pub const HUD_HEIGHT: f32 = 38.0;
/// `RowLayout.spacing: 14`.
const ITEM_SPACING: f32 = 22.0;
/// `implicitWidth: layout.implicitWidth + 28`.
const HORIZONTAL_PADDING: f32 = 36.0;
/// `anchors.bottomMargin: 18` in StreamView.qml.
pub const HUD_BOTTOM_MARGIN: f32 = 18.0;

/// One entry of the pill: its text and colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HudItem {
    pub text: String,
    pub color: Color32,
}

impl HudItem {
    fn new(text: impl Into<String>, color: Color32) -> Self {
        Self {
            text: text.into(),
            color,
        }
    }
}

/// `StreamHUD.latencyColor()`: accent below 60 ms, warning below 120 ms, danger above.
pub fn latency_color(round_trip_ms: f64) -> Color32 {
    if round_trip_ms < 60.0 {
        theme::ACCENT
    } else if round_trip_ms < 120.0 {
        theme::WARNING
    } else {
        theme::DANGER
    }
}

/// Reference thresholds for decoder-submission gaps at 60 FPS. These indicate input
/// cadence irregularity, not measured display stutter or its cause.
pub fn frame_gap_color(gap_ms: u64) -> Color32 {
    if gap_ms <= 25 {
        theme::TEXT_SECONDARY
    } else if gap_ms <= 45 {
        theme::WARNING
    } else {
        theme::DANGER
    }
}

/// The text of the marker shown while the stream view draws through the CPU image path.
pub const CPU_VIDEO_LABEL: &str = "CPU video";

/// The entries StreamHUD.qml shows for `s`, in its order, followed by the new latency
/// fields. Entries whose value is unknown (zero) are left out, like the QML `visible`
/// bindings. The upscale label reads `1440p → 2160p FSR` or `1440p → 2160p FX` for
/// MetalFX, from `StreamSnapshot::upscaler_label` (PORTING_PLAN §5.4 keeps the two
/// distinct; the Qt app only ever said `FX`).
pub fn hud_items(s: &StreamSnapshot) -> Vec<HudItem> {
    hud_items_for_path(s, false)
}

/// [`hud_items`] plus, when `cpu_video` is set, a warning-coloured [`CPU_VIDEO_LABEL`]:
/// the stream view reverted from the GPU path to CPU conversion (what MetalVideoItem's
/// `nativeVideoEnabled == false` meant, which the Qt HUD never showed).
pub fn hud_items_for_path(s: &StreamSnapshot, cpu_video: bool) -> Vec<HudItem> {
    let mut items = Vec::with_capacity(11);
    let height = s
        .decoded_size
        .and_then(|(_, h)| i32::try_from(h).ok())
        .unwrap_or_else(|| s.resolution_height());
    if height > 0 {
        let mut text = format!("{height}p");
        if s.upscaled && s.output_height > 0 {
            text.push_str(&format!(" → {}p", s.output_height));
            if !s.upscaler_label.is_empty() {
                text.push(' ');
                text.push_str(&s.upscaler_label);
            }
        } else if !s.upscaled && s.upscaler_label == "RCAS" {
            // Native size with sharpening only ("1080p RCAS").
            text.push(' ');
            text.push_str(&s.upscaler_label);
        }
        items.push(HudItem::new(text, theme::TEXT_PRIMARY));
    }
    let fps = s.stats.frames_per_second;
    if fps > 0.0 {
        items.push(HudItem::new(
            format!("{} input fps", fps.round() as i64),
            theme::TEXT_PRIMARY,
        ));
    }
    // Longest accepted decoder-submission interval in the last health window (~5 s).
    let gap = s.decode_stats.max_submit_gap_ms;
    if gap > 0 && fps > 0.0 {
        items.push(HudItem::new(
            format!("input max (~5s) {gap} ms"),
            frame_gap_color(gap),
        ));
    }
    let mbps = s.bitrate_mbps();
    if mbps > 0.0 {
        items.push(HudItem::new(format!("{mbps:.1} Mbps"), theme::TEXT_PRIMARY));
    }
    let rtt = s.stats.round_trip_time_ms;
    if rtt > 0.0 {
        items.push(HudItem::new(
            format!("{} ms", rtt.round() as i64),
            latency_color(rtt),
        ));
    }
    if s.stats.packets_lost > 0 {
        items.push(HudItem::new(
            format!("{} lost", s.stats.packets_lost),
            theme::WARNING,
        ));
    }
    // New in the Rust port: per-stage latency (PORTING_PLAN §4).
    if s.decode_ms_avg > 0.0 {
        let text = if s.decode_ms_max > 0.0 {
            format!("dec {:.1}/{:.1} ms", s.decode_ms_avg, s.decode_ms_max)
        } else {
            format!("dec {:.1} ms", s.decode_ms_avg)
        };
        items.push(HudItem::new(text, theme::TEXT_SECONDARY));
    }
    if s.gpu_ms > 0.0 {
        items.push(HudItem::new(
            format!("gpu {:.2} ms", s.gpu_ms),
            theme::TEXT_SECONDARY,
        ));
    }
    if s.frame_age_ms > 0.0 {
        items.push(HudItem::new(
            format!("age {:.0} ms", s.frame_age_ms),
            theme::TEXT_SECONDARY,
        ));
    }
    if s.jitter_ms_avg > 0.0 {
        let text = if s.jitter_ms_max > 0.0 {
            format!("jit {:.1}/{:.1} ms", s.jitter_ms_avg, s.jitter_ms_max)
        } else {
            format!("jit {:.1} ms", s.jitter_ms_avg)
        };
        items.push(HudItem::new(text, theme::TEXT_SECONDARY));
    }
    // Estimated render completion age, not compositor presentation or display latency.
    if s.present_ms > 0.0 {
        items.push(HudItem::new(
            format!("render ≤{:.0} ms", s.present_ms.ceil()),
            theme::TEXT_SECONDARY,
        ));
    }
    if cpu_video {
        items.push(HudItem::new(CPU_VIDEO_LABEL, theme::WARNING));
    }
    items
}

/// The text of the whole pill, for accessibility and tests.
pub fn hud_text(items: &[HudItem]) -> String {
    items
        .iter()
        .map(|i| i.text.as_str())
        .collect::<Vec<_>>()
        .join("  ")
}

/// `StreamHUD` as a widget: reads the stream snapshot and paints the pill.
pub struct StreamHud {
    stream: StreamHandle,
    history: RefCell<History>,
}

impl StreamHud {
    pub fn new(stream: StreamHandle) -> Self {
        Self {
            stream,
            history: RefCell::new(History::default()),
        }
    }

    pub fn reset(&self) {
        *self.history.borrow_mut() = History::default();
    }

    /// `visible: stream.hudEnabled && stream.connected`.
    pub fn visible(s: &StreamSnapshot) -> bool {
        s.hud_enabled && s.connected()
    }

    /// Paints the pill horizontally centred at the bottom of `area` (18 pt margin) when
    /// visible. Returns the rectangle it covered.
    pub fn show(&self, ui: &mut egui::Ui, area: Rect) -> Option<Rect> {
        let snapshot = self.stream.read();
        self.show_snapshot(ui, area, &snapshot)
    }

    /// Like [`StreamHud::show`] with an already read snapshot.
    pub fn show_snapshot(&self, ui: &mut egui::Ui, area: Rect, s: &StreamSnapshot) -> Option<Rect> {
        self.show_snapshot_for_path(ui, area, s, false)
    }

    /// Like [`StreamHud::show_snapshot`], with the CPU video marker when `cpu_video` is set
    /// (see [`hud_items_for_path`]).
    pub fn show_snapshot_for_path(
        &self,
        ui: &mut egui::Ui,
        area: Rect,
        s: &StreamSnapshot,
        cpu_video: bool,
    ) -> Option<Rect> {
        let now = ui.input(|i| i.time);
        self.history.borrow_mut().sample(now, s);
        if !Self::visible(s) {
            return None;
        }
        self.show_details(ui, area, s);
        let items = hud_items_for_path(s, cpu_video);
        if items.is_empty() {
            return None;
        }
        let bottom_centre = pos2(area.center().x, area.max.y - HUD_BOTTOM_MARGIN);
        // Wrap the readouts instead of letting a long pill extend off-screen.
        let mut rows: Vec<Vec<HudItem>> = vec![Vec::new()];
        for item in items {
            let row = rows.last_mut().unwrap();
            row.push(item);
            if row.len() > 1 && pill_size(ui, row).x > area.width() - 24.0 {
                let last = row.pop().unwrap();
                rows.push(vec![last]);
            }
        }
        let mut covered = Rect::NOTHING;
        for (index, row) in rows.iter().rev().enumerate() {
            let rect = ui
                .push_id(index, |ui| {
                    paint_pill(
                        ui,
                        bottom_centre - vec2(0.0, index as f32 * (HUD_HEIGHT + 4.0)),
                        row,
                    )
                })
                .inner;
            covered = covered.union(rect);
        }
        Some(covered)
    }
}

#[derive(Default)]
struct History {
    points: VecDeque<(f64, [Option<f64>; 3])>,
    title: String,
}

impl History {
    fn sample(&mut self, now: f64, s: &StreamSnapshot) {
        if !s.connected() || self.title != s.title_id {
            self.points.clear();
            self.title = s.title_id.clone();
        }
        if !s.connected() {
            return;
        }
        while self
            .points
            .front()
            .is_some_and(|(time, _)| now - time > 60.0)
        {
            self.points.pop_front();
        }
        if self.points.back().is_some_and(|(time, _)| now - time < 1.0) {
            return;
        }
        let valid = |v: f64| (v.is_finite() && v > 0.0).then_some(v);
        let rate = |v: f64| {
            (v.is_finite() && v >= 0.0 && (s.pipeline_stats_ready || v > 0.0)).then_some(v)
        };
        self.points.push_back((
            now,
            [
                rate(s.stats.frames_per_second),
                rate(s.bitrate_mbps()),
                valid(s.stats.round_trip_time_ms),
            ],
        ));
    }
}

fn detail_rows(s: &StreamSnapshot) -> Vec<(&'static str, String)> {
    if s.is_pc {
        let p = s.pc_stats.unwrap_or_default();
        return vec![
            ("Source", "Native PC streaming · H.264 SDR / stereo".into()),
            ("Decoder queue accepted / full / unavailable", format!("{} / {} / {}", p.decoder_submitted, p.decoder_queue_full, p.decoder_unavailable)),
            ("Decoder outputs / errors", format!("{} / {}", s.decode_stats.frames_decoded, s.decode_stats.decode_errors)),
            ("Decode callback latency avg / max", latency_text(s.decode_stats.decode)),
            ("Recovery gated / explicit IDR requests", format!("{} / {}", p.recovery_gated, p.keyframe_requests)),
            ("Audio concealment requests / decode errors / busy output", format!("{} / {} / {}", p.audio_concealment_requests, p.audio_decode_errors, p.audio_output_busy)),
            ("Native callback panics", p.callback_panics.to_string()),
            ("Network / display timing", "PC RTT, packet loss, bitrate and actual display feedback unavailable; queue acceptance is not presentation.".into()),
        ];
    }
    if !s.pipeline_stats_ready {
        return vec![("Pipeline", "Waiting for measurements…".into())];
    }
    let d = &s.decode_stats;
    let v = &s.video_stats;
    let limit = s.stats.bitrate_limit_kbps;
    vec![
        (
            "Latest setup attempt · excludes prior authentication",
            startup_text(s),
        ),
        (
            "Launch preparation · separate from attempt clocks",
            s.startup_preparation.map_or("Unavailable".into(), |p| {
                format!(
                    "{:?} · {}",
                    p.outcome,
                    p.elapsed_ms
                        .map_or("not completed".into(), |ms| format!("{ms} ms"))
                )
            }),
        ),
        (
            "Launch → first recorded mailbox publication · not display",
            s.output_timing
                .launch_to_first_recorded_publication_ms
                .map_or("Unavailable".into(), |ms| format!("{ms} ms")),
        ),
        (
            "Startup resolution request · not a guarantee",
            size_text(s.requested_size),
        ),
        ("Latest decoded frame size", size_text(s.decoded_size)),
        (
            "Reported stream size",
            if s.resolution_width() > 0 && s.resolution_height() > 0 {
                format!("{} × {}", s.resolution_width(), s.resolution_height())
            } else {
                "Unavailable".into()
            },
        ),
        (
            "Local output height · includes upscaling",
            if s.output_height > 0 {
                format!("{}p", s.output_height)
            } else {
                "Unavailable".into()
            },
        ),
        (
            "Receiver bitrate ceiling · below selected maximum",
            if limit > 0 {
                format!("{:.1} Mbps", f64::from(limit) / 1000.0)
            } else {
                "None".into()
            },
        ),
        (
            "Controller sampling · active / focused / detected",
            format!(
                "{} / {} / {}",
                s.input_source.active, s.input_source.focused, s.input_source.connected
            ),
        ),
        (
            "Local controller samples / button samples",
            format!(
                "{} / {}",
                s.input_source.samples, s.input_source.button_samples
            ),
        ),
        (
            "A samples · physical / filtered / queued",
            format!(
                "{} / {} / {}",
                s.input_source.physical_a_samples,
                s.input_source.filtered_a_samples,
                s.input_source.queued_a_samples
            ),
        ),
        (
            "Input path · control / input / handshake / auth sequence / flush",
            s.input_path.map_or("Unavailable".into(), |p| {
                format!(
                    "{} / {} / {} / {} / {}",
                    p.control_open,
                    p.input_open,
                    p.message_ready,
                    p.authorization_started,
                    p.flush_running
                )
            }),
        ),
        (
            "Input transport enqueues · accepted / rejected",
            s.input_path.map_or("Unavailable".into(), |p| {
                format!(
                    "{} / {} · not Xbox acknowledgements",
                    p.enqueue_successes, p.enqueue_failures
                )
            }),
        ),
        ("Video packets lost", v.lost_packets.to_string()),
        (
            "Keyframe requests / observed wait ms · not displayed freeze",
            format!(
                "{} / {} total / {} current",
                d.keyframe_requests, d.keyframe_wait_total_ms, d.keyframe_wait_current_ms
            ),
        ),
        (
            "Configured wgpu surface · not scanout",
            s.presentation.map_or("Unavailable".into(), |p| {
                format!(
                    "{:?} · latency {:?} · supported mask {}",
                    p.configured, p.configured_frame_latency, p.supported_mask
                )
            }),
        ),
        (
            "UI queue submissions / present requests · not displayed video",
            s.presentation.map_or("Unavailable".into(), |p| {
                format!("{} / {}", p.ui_queue_submissions, p.ui_present_requests)
            }),
        ),
        (
            "RTP interarrival jitter · not buffer wait",
            v.network_jitter_us.map_or("Unavailable".into(), |us| {
                format!("{:.3} ms", f64::from(us) / 1000.0)
            }),
        ),
        (
            "Audio zero-filled samples / omitted chunks · app lifetime",
            s.audio_health.map_or("Unavailable".into(), |audio| {
                format!("{} / {}", audio.underrun_samples, audio.dropped_chunks)
            }),
        ),
        ("Incomplete video frames dropped", v.dropped.to_string()),
        (
            "Latest input-window max gap · ~1s",
            format!("{} ms", d.window_submit_gap_ms),
        ),
        (
            "Retained health-window max gap · ~5s",
            format!("{} ms", d.max_submit_gap_ms),
        ),
        ("Decode queue drops", d.dropped_full.to_string()),
        ("Frames skipped during recovery", d.gated.to_string()),
        ("Frames without a decoder", d.unavailable.to_string()),
        ("Decoder errors", d.decode_errors.to_string()),
        ("Frames decoded", d.frames_decoded.to_string()),
        (
            "Released access units / s",
            format!("{:.1}", d.assembled_aus_per_second),
        ),
        (
            "Delivered output FPS",
            format!("{:.1}", d.decoded_frames_per_second),
        ),
        (
            "AU release · avg/p50/p95/p99/max",
            cadence_text(d.assembly_intervals),
        ),
        (
            "Input cadence · avg/p50/p95/p99/max",
            cadence_text(d.submit_intervals),
        ),
        (
            "Packet assembly · avg / max",
            latency_text(d.packet_assembly),
        ),
        ("Ordered wait · avg / max", latency_text(d.ordered_wait)),
        (
            "Input RTP timestamp / gen",
            d.last_decode_input.map_or("Unavailable".into(), |t| {
                format!("{:08x} / {}", t.source.rtp_timestamp, t.generation)
            }),
        ),
        ("Decode queue wait · avg / max", latency_text(d.queue_wait)),
        ("Decode call · avg / max", latency_text(d.decode_call)),
        (
            "Timing samples omitted",
            d.timing_samples_dropped.to_string(),
        ),
        (
            "Pacer input drops · app total",
            s.pacer_input_drops.to_string(),
        ),
        (
            "Pacer queue evictions · app total",
            s.pacer_evictions.to_string(),
        ),
        (
            "Output telemetry omissions · app total",
            s.output_timing.omitted.to_string(),
        ),
        (
            "Decoded callback · FPS / p95 / p99 / max",
            output_text(s.output_timing.decoded),
        ),
        (
            "Optional pacer release · FPS / p95 / p99 / max",
            output_text(s.output_timing.paced),
        ),
        (
            "Mailbox publish · FPS / p95 / p99 / max",
            output_text(s.output_timing.published),
        ),
        (
            "Decoded / publish silence",
            format!(
                "{} / {}",
                silence_text(s.output_timing.decoded.silence_ms),
                silence_text(s.output_timing.published.silence_ms)
            ),
        ),
        (
            "Decoded source mapped / unknown",
            format!(
                "{} / {}",
                s.output_timing.decoded.mapped_outputs, s.output_timing.decoded.unmapped_outputs
            ),
        ),
        (
            "Latest decoded RTP / gen / input",
            s.output_timing
                .decoded
                .last_source
                .map_or("Unknown".into(), |s| {
                    format!(
                        "{:08x} / {} / {}",
                        s.rtp_timestamp, s.generation, s.input_id
                    )
                }),
        ),
        (
            "Latest mailbox RTP / gen / input",
            s.output_timing
                .published
                .last_source
                .map_or("Unknown".into(), |s| {
                    format!(
                        "{:08x} / {} / {}",
                        s.rtp_timestamp, s.generation, s.input_id
                    )
                }),
        ),
        (
            "Mailbox acquisition · FPS / p95 / p99 / max",
            output_text(s.output_timing.consumed),
        ),
        (
            "Mailbox handoff · avg / max",
            work_text(s.output_timing.consumed.work),
        ),
        (
            "GPU preparation · callbacks / s",
            s.output_timing
                .gpu_prepared
                .fps
                .map_or("Waiting…".into(), |n| format!("{n:.1}")),
        ),
        (
            "GPU prepare CPU time · avg / max",
            work_text(s.output_timing.gpu_prepared.work),
        ),
        (
            "Mailbox overwrites / cleared unread · app",
            s.mailbox_stats.map_or("Waiting…".into(), |m| {
                format!("{} / {}", m.overwritten, m.cleared_unread)
            }),
        ),
        (
            "Known stale mailbox frames rejected · app",
            s.mailbox_stats
                .map_or("Waiting…".into(), |m| m.stale_rejected.to_string()),
        ),
        (
            "Stale GPU callbacks skipped · app",
            s.mailbox_stats
                .map_or("Waiting…".into(), |m| m.stale_render_skipped.to_string()),
        ),
        (
            "Nominal RTP clock · last observation",
            s.output_timing.rtp_clock.map_or("Waiting…".into(), |c| {
                format!(
                    "{} Hz / {}",
                    c.nominal_rate_hz,
                    c.last_event
                        .map_or("Waiting…", crate::rtp_clock::ClockEvent::label)
                )
            }),
        ),
        (
            "Latest RTP step · not source FPS",
            s.output_timing
                .rtp_clock
                .and_then(|c| c.last_step_ms)
                .map_or("Unavailable".into(), |ms| format!("{ms:.3} ms")),
        ),
        (
            "Largest mapped forward RTP step · epoch",
            s.output_timing
                .rtp_clock
                .and_then(|c| c.max_step_ms)
                .map_or("Unavailable".into(), |ms| format!("{ms:.3} ms")),
        ),
        (
            "RTP publication phase · not latency",
            s.output_timing
                .rtp_clock
                .and_then(|c| c.last_phase_ms)
                .map_or("Unavailable".into(), |ms| format!("{ms:+.3} ms")),
        ),
        (
            "Observed repeated RTP / input",
            s.output_timing.rtp_clock.map_or("Waiting…".into(), |c| {
                format!("{} / {}", c.repeated_timestamps, c.repeated_inputs)
            }),
        ),
        (
            "RTP reanchors · gen / idle / jump / phase",
            s.output_timing.rtp_clock.map_or("Waiting…".into(), |c| {
                format!(
                    "{} / {} / {} / {}",
                    c.generation_resets, c.idle_resets, c.discontinuity_resets, c.phase_reanchors
                )
            }),
        ),
        ("Actual GPU submission cadence", "Unavailable".into()),
        ("Displayed FPS", "Unavailable".into()),
        ("Compositor / display timing", "Unavailable".into()),
        ("Audio packets lost", s.stats.audio_packets_lost.to_string()),
        ("Retransmission requests (NACK)", v.nacks.to_string()),
        ("Video resyncs", v.resyncs.to_string()),
        (
            "Decode queue + submit · avg / max",
            if d.queue.avg_ms > 0.0 {
                format!("{:.1} / {:.1} ms", d.queue.avg_ms, d.queue.max_ms)
            } else {
                "—".into()
            },
        ),
    ]
}

fn startup_text(s: &StreamSnapshot) -> String {
    s.startup_history
        .attempts
        .iter()
        .flatten()
        .last()
        .map_or("Unavailable".into(), |a| {
            let reached = nexus_stream::startup::Stage::ALL
                .into_iter()
                .rev()
                .find_map(|stage| a.stages_ms[stage as usize].map(|ms| (stage, ms)));
            reached.map_or("Unavailable".into(), |(stage, ms)| {
                format!(
                    "#{} · {:?} · {} at {:.3} s",
                    a.number,
                    a.outcome,
                    stage.label(),
                    ms as f64 / 1000.0
                )
            })
        })
}

fn size_text(size: Option<(u32, u32)>) -> String {
    size.map_or("Unavailable".into(), |(w, h)| format!("{w} × {h}"))
}

fn work_text(work: Option<crate::output_timing::WorkStats>) -> String {
    work.map_or("Unavailable".into(), |w| {
        format!(
            "{:.2} / {:.2} ms ({} samples)",
            w.avg_ms, w.max_ms, w.samples
        )
    })
}

fn output_text(s: crate::output_timing::StageStats) -> String {
    let Some(fps) = s.fps else {
        return "Waiting for measurements…".into();
    };
    if s.intervals == 0 {
        return format!("{fps:.1} / — / — / —");
    }
    format!(
        "{fps:.1} / {:.2} / {:.2} / {:.2} ms",
        s.p95_ms, s.p99_ms, s.max_ms
    )
}

fn silence_text(ms: Option<u64>) -> String {
    ms.map_or("Unobserved".into(), |ms| format!("{ms} ms"))
}

fn cadence_text(c: nexus_stream::cadence::CadenceStats) -> String {
    if c.samples == 0 {
        "—".into()
    } else {
        format!(
            "{:.1}/{}/{}/{}/{} ms",
            c.avg_ms, c.p50_ms, c.p95_ms, c.p99_ms, c.max_ms
        )
    }
}

fn latency_text(t: nexus_stream::decode_thread::DecodeLatency) -> String {
    if t.samples == 0 {
        "—".into()
    } else {
        format!("{:.2} / {:.2} ms", t.avg_ms, t.max_ms)
    }
}

impl StreamHud {
    fn show_details(&self, ui: &mut egui::Ui, area: Rect, s: &StreamSnapshot) {
        egui::Area::new(ui.scope_id().with("stream-details"))
            .order(egui::Order::Foreground)
            .fixed_pos(area.min + vec2(12.0, 64.0))
            .constrain_to(area)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).fill(Color32::from_black_alpha(225)).show(ui, |ui| {
                    egui::CollapsingHeader::new("Detailed stats").show(ui, |ui| {
                        ui.set_width((area.width() - 72.0).clamp(180.0, 430.0));
                        // Area remembers its collapsed height. Explicitly grow the content
                        // rectangle before ScrollArea measures it, or it stays trapped in
                        // that old height and shows only one counter.
                        let content_height = (area.height() - 190.0).clamp(100.0, 590.0);
                        ui.set_height(content_height);
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .max_height(content_height)
                            .show(ui, |ui| {
                            ui.label("Pipeline measurements · counters reset for each stream");
                            egui::Grid::new("performance-counters").min_row_height(18.0).spacing(vec2(14.0, 4.0)).striped(true).show(ui, |ui| {
                                for (label, value) in detail_rows(s) {
                                    ui.label(label); ui.monospace(value); ui.end_row();
                                }
                            });
                            ui.add_space(8.0);
                            ui.label("Last 60 seconds · sampled once per second");
                            let history = self.history.borrow();
                            for (index, label) in ["Decoder input · FPS", "Bitrate · Mbps", "RTT · ms"].iter().enumerate() {
                                graph(ui, label, &history, index);
                            }
                            ui.small("RTT is network round-trip time, not input-to-screen latency. Gaps mean no measurement.");
                            ui.small("Input FPS and input max measure accepted decoder submissions. Input max retains the last published ~5-second window until the next update; it is not current latency. Render age is an upper-bound estimate at GPU completion. Actual display timing is unavailable; these values alone cannot identify a stutter cause.");
                            ui.small("Cadence: last 256 observed intervals, in milliseconds. A stopped stage retains its last intervals; zero FPS indicates no output in the latest stats window. Decode call duration includes synchronous submission, not asynchronous GPU execution.");
                        });
                    });
                });
            });
    }
}

fn graph(ui: &mut egui::Ui, label: &str, history: &History, index: usize) {
    let current = history.points.back().and_then(|(_, values)| values[index]);
    let maximum = history
        .points
        .iter()
        .filter_map(|(_, values)| values[index])
        .fold(1.0_f64, f64::max);
    ui.label(format!(
        "{label}   {}   (scale 0–{maximum:.1})",
        current
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "—".into())
    ));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, 4.0, Color32::from_white_alpha(12));
    let now = ui.input(|i| i.time);
    let mut previous = None;
    for (time, values) in &history.points {
        if let Some(value) = values[index] {
            let point = pos2(
                rect.right() - ((now - time) / 60.0) as f32 * rect.width(),
                rect.bottom() - (value / maximum) as f32 * rect.height(),
            );
            if let Some((last_time, last_point)) = previous
                && time - last_time < 2.0
            {
                ui.painter()
                    .line_segment([last_point, point], Stroke::new(1.5, theme::ACCENT));
            }
            previous = Some((*time, point));
        } else {
            previous = None;
        }
    }
}

/// Size of the pill for `items`, without painting.
///
/// The text uses the monospace family: it is the one bundled family with `→` and it keeps
/// the numbers from jumping as they change.
pub fn pill_size(ui: &egui::Ui, items: &[HudItem]) -> Vec2 {
    let font = hud_font();
    let text_width: f32 = items
        .iter()
        .map(|item| {
            ui.painter()
                .layout_no_wrap(item.text.clone(), font.clone(), item.color)
                .size()
                .x
        })
        .sum::<f32>()
        + ITEM_SPACING * (items.len().saturating_sub(1)) as f32;
    vec2(text_width + HORIZONTAL_PADDING, HUD_HEIGHT)
}

/// Paints `items` in one pill whose bottom centre is at `bottom_centre`.
/// Tabular-looking medium weight for the readouts.
fn hud_font() -> egui::FontId {
    theme::font_w(13.0, theme::Weight::Medium)
}

fn paint_pill(ui: &mut egui::Ui, bottom_centre: Pos2, items: &[HudItem]) -> Rect {
    let font = hud_font();
    let galleys: Vec<_> = items
        .iter()
        .map(|item| {
            ui.painter()
                .layout_no_wrap(item.text.clone(), font.clone(), item.color)
        })
        .collect();
    let size = pill_size(ui, items);
    let rect = Rect::from_min_size(bottom_centre - vec2(size.x / 2.0, size.y), size);

    let painter = ui.painter();
    // color: rgba(0, 0, 0, 0.55); border: rgba(1, 1, 1, 0.12); radius: height / 2.
    painter.rect(
        rect,
        CornerRadius::same((HUD_HEIGHT / 2.0) as u8),
        Color32::from_black_alpha(170),
        Stroke::new(1.0, Color32::from_white_alpha(22)),
        StrokeKind::Inside,
    );
    let mut x = rect.min.x + HORIZONTAL_PADDING / 2.0;
    let count = galleys.len();
    for (i, galley) in galleys.into_iter().enumerate() {
        let pos = pos2(x, rect.center().y - galley.size().y / 2.0);
        x += galley.size().x + ITEM_SPACING;
        painter.galley(pos, galley, Color32::PLACEHOLDER);
        if i + 1 < count {
            painter.circle_filled(
                pos2(x - ITEM_SPACING / 2.0, rect.center().y),
                1.6,
                Color32::from_white_alpha(70),
            );
        }
    }

    // Expose the pill text to accessibility (and egui_kittest).
    let text = hud_text(items);
    let response = ui.interact(rect, ui.scope_id().with("stream-hud"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.clone()));
    rect
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_proto::streaming_types::{StreamLifecycleState, StreamingStatsSnapshot};

    fn sample() -> StreamSnapshot {
        StreamSnapshot {
            lifecycle: StreamLifecycleState::Connected,
            hud_enabled: true,
            upscaled: true,
            output_height: 2160,
            upscaler_label: "FSR".into(),
            decode_ms_avg: 4.25,
            decode_ms_max: 7.9,
            gpu_ms: 0.812,
            frame_age_ms: 11.6,
            jitter_ms_avg: 1.94,
            jitter_ms_max: 12.0,
            present_ms: 18.3,
            stats: StreamingStatsSnapshot {
                bitrate_kbps: 14_560,
                frames_per_second: 59.6,
                round_trip_time_ms: 38.4,
                packets_lost: 3,
                negotiated_width: 2560,
                negotiated_height: 1440,
                ..StreamingStatsSnapshot::default()
            },
            ..StreamSnapshot::default()
        }
    }

    #[test]
    fn formats_a_sample_snapshot_like_streamhud_qml() {
        let items = hud_items(&sample());
        let texts: Vec<&str> = items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "1440p → 2160p FSR",
                "60 input fps",
                "14.6 Mbps",
                "38 ms",
                "3 lost",
                "dec 4.2/7.9 ms",
                "gpu 0.81 ms",
                "age 12 ms",
                "jit 1.9/12.0 ms",
                "render ≤19 ms",
            ]
        );
        assert_eq!(items[0].color, theme::TEXT_PRIMARY);
        assert_eq!(items[3].color, theme::ACCENT, "38 ms is below 60");
        assert_eq!(items[4].color, theme::WARNING, "loss is always a warning");
        assert_eq!(
            hud_text(&items),
            "1440p → 2160p FSR  60 input fps  14.6 Mbps  38 ms  3 lost  dec 4.2/7.9 ms  gpu 0.81 ms  age 12 ms  jit 1.9/12.0 ms  render ≤19 ms"
        );
        assert_eq!(items[8].color, theme::TEXT_SECONDARY);
        assert_eq!(items[9].color, theme::TEXT_SECONDARY);
    }

    #[test]
    fn resolution_without_upscaling_has_no_arrow() {
        let mut s = sample();
        s.upscaled = false;
        assert_eq!(hud_items(&s)[0].text, "1440p");
        s.upscaled = true;
        s.output_height = 0;
        assert_eq!(hud_items(&s)[0].text, "1440p", "unknown output height");
        // Native size with sharpening only.
        s.upscaled = false;
        s.upscaler_label = "RCAS".into();
        assert_eq!(hud_items(&s)[0].text, "1440p RCAS");
    }

    #[test]
    fn startup_summary_is_unavailable_until_observed_and_uses_the_latest_attempt() {
        let mut s = sample();
        assert_eq!(startup_text(&s), "Unavailable");
        let mut stages = [None; nexus_stream::startup::STAGES];
        stages[0] = Some(0);
        stages[5] = Some(1250);
        let a = nexus_stream::startup::Attempt {
            number: 1,
            stages_ms: stages,
            ended_ms: Some(2000),
            outcome: nexus_stream::startup::Outcome::Retrying,
        };
        s.startup_history.attempts[0] = Some(a);
        assert!(startup_text(&s).contains("SDP answer received at 1.250 s"));
        s.startup_history.attempts[1] = Some(nexus_stream::startup::Attempt {
            number: 2,
            stages_ms: [Some(0), None, None, None, None, None, None, None],
            ended_ms: None,
            outcome: nexus_stream::startup::Outcome::InProgress,
        });
        assert!(startup_text(&s).contains("#2 · InProgress · Attempt started at 0.000 s"));
    }

    #[test]
    fn requested_decoded_and_local_output_sizes_remain_distinct() {
        let mut s = sample();
        s.pipeline_stats_ready = true;
        s.requested_size = Some((1920, 1080));
        s.decoded_size = Some((1280, 720));
        s.stats.negotiated_width = 1920;
        s.stats.negotiated_height = 1080;
        s.output_height = 1440;
        s.upscaled = true;
        s.upscaler_label = "FSR".into();
        let rows = detail_rows(&s);
        assert!(rows.contains(&(
            "Startup resolution request · not a guarantee",
            "1920 × 1080".into()
        )));
        assert!(rows.contains(&("Latest decoded frame size", "1280 × 720".into())));
        assert!(rows.contains(&("Local output height · includes upscaling", "1440p".into())));
        assert!(hud_text(&hud_items(&s)).contains("720p → 1440p FSR"));
    }

    #[test]
    fn submission_cadence_does_not_claim_display_measurements() {
        let mut s = sample();
        s.pipeline_stats_ready = true;
        s.decode_stats.max_submit_gap_ms = 48;
        let text = hud_text(&hud_items(&s));
        assert!(text.contains("60 input fps"));
        assert!(text.contains("input max (~5s) 48 ms"));
        assert!(text.contains("render ≤19 ms"));
        let rows = detail_rows(&s);
        assert!(rows.contains(&("Displayed FPS", "Unavailable".into())));
        assert!(rows.contains(&("Compositor / display timing", "Unavailable".into())));
    }

    #[test]
    fn upscaler_label_follows_the_renderer() {
        let mut s = sample();
        s.upscaler_label = "FX".into();
        assert_eq!(hud_items(&s)[0].text, "1440p → 2160p FX", "MetalFX");
        s.upscaler_label.clear();
        assert_eq!(hud_items(&s)[0].text, "1440p → 2160p", "unknown upscaler");
    }

    #[test]
    fn zero_values_are_hidden() {
        let s = StreamSnapshot {
            lifecycle: StreamLifecycleState::Connected,
            hud_enabled: true,
            ..StreamSnapshot::default()
        };
        assert!(hud_items(&s).is_empty());

        let mut s = sample();
        s.stats.round_trip_time_ms = 0.0;
        s.stats.packets_lost = 0;
        s.decode_ms_max = 0.0;
        s.gpu_ms = 0.0;
        s.frame_age_ms = 0.0;
        s.jitter_ms_max = 0.0;
        s.present_ms = 0.0;
        let texts: Vec<String> = hud_items(&s).into_iter().map(|i| i.text).collect();
        assert_eq!(
            texts,
            [
                "1440p → 2160p FSR",
                "60 input fps",
                "14.6 Mbps",
                "dec 4.2 ms",
                "jit 1.9 ms"
            ]
        );
        s.jitter_ms_avg = 0.0;
        let texts: Vec<String> = hud_items(&s).into_iter().map(|i| i.text).collect();
        assert_eq!(
            texts,
            [
                "1440p → 2160p FSR",
                "60 input fps",
                "14.6 Mbps",
                "dec 4.2 ms"
            ]
        );
    }

    #[test]
    fn cpu_video_marker_is_appended_only_when_asked() {
        let s = sample();
        assert_eq!(hud_items_for_path(&s, false), hud_items(&s));
        let items = hud_items_for_path(&s, true);
        let last = items.last().expect("marker");
        assert_eq!(last.text, CPU_VIDEO_LABEL);
        assert_eq!(last.color, theme::WARNING);
        assert_eq!(items.len(), hud_items(&s).len() + 1);
        // Even an otherwise empty pill carries the marker.
        let bare = StreamSnapshot {
            lifecycle: StreamLifecycleState::Connected,
            hud_enabled: true,
            ..StreamSnapshot::default()
        };
        assert_eq!(hud_text(&hud_items_for_path(&bare, true)), CPU_VIDEO_LABEL);
    }

    #[test]
    fn latency_is_colour_coded() {
        assert_eq!(latency_color(0.0), theme::ACCENT);
        assert_eq!(latency_color(59.9), theme::ACCENT);
        assert_eq!(latency_color(60.0), theme::WARNING);
        assert_eq!(latency_color(119.9), theme::WARNING);
        assert_eq!(latency_color(120.0), theme::DANGER);
        assert_eq!(latency_color(400.0), theme::DANGER);

        let mut s = sample();
        s.stats.round_trip_time_ms = 95.0;
        assert_eq!(hud_items(&s)[3].color, theme::WARNING);
        s.stats.round_trip_time_ms = 180.0;
        assert_eq!(hud_items(&s)[3].color, theme::DANGER);
    }

    #[test]
    fn visible_only_when_enabled_and_connected() {
        let mut s = sample();
        assert!(StreamHud::visible(&s));
        s.hud_enabled = false;
        assert!(!StreamHud::visible(&s));
        s.hud_enabled = true;
        s.lifecycle = StreamLifecycleState::ConnectingWebRTC;
        assert!(!StreamHud::visible(&s));
    }

    #[test]
    fn paints_the_pill_with_the_joined_text_as_label() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let stream = StreamHandle::detached(sample());
        let hud = StreamHud::new(stream);
        // No `allow_missing_glyphs`: the test also proves the UI font has `→`.
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1600.0, 700.0))
            .with_context_setup(theme::apply)
            .build_ui(|ui| {
                let area = ui.max_rect();
                let rect = hud.show(ui, area).expect("visible");
                assert!((rect.height() - HUD_HEIGHT).abs() < 0.01);
                assert!((rect.max.y - (area.max.y - HUD_BOTTOM_MARGIN)).abs() < 0.01);
                assert!((rect.center().x - area.center().x).abs() < 0.5);
            });
        harness.run();
        let expected = hud_text(&hud_items(&sample()));
        harness.get_by_label(&expected);
    }

    #[test]
    fn history_is_bounded_throttled_and_resets_between_sessions() {
        let mut history = History::default();
        let mut s = sample();
        for second in 0..120 {
            history.sample(second as f64, &s);
            history.sample(second as f64 + 0.1, &s);
        }
        assert!(history.points.len() <= 61);
        assert_eq!(history.points.back().unwrap().0, 119.0);
        s.stats.round_trip_time_ms = f64::NAN;
        s.pipeline_stats_ready = true;
        s.stats.frames_per_second = 0.0;
        history.sample(120.0, &s);
        assert_eq!(history.points.back().unwrap().1[2], None);
        assert_eq!(history.points.back().unwrap().1[0], Some(0.0));
        s.lifecycle = nexus_proto::streaming_types::StreamLifecycleState::Idle;
        history.sample(121.0, &s);
        assert!(history.points.is_empty());
    }

    #[test]
    fn details_expand_and_narrow_hud_stays_inside_window() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let mut s = sample();
        s.pipeline_stats_ready = true;
        s.decode_stats.decode_errors = 7;
        let hud = StreamHud::new(StreamHandle::detached(s));
        let mut harness = Harness::builder()
            .with_size(egui::vec2(650.0, 750.0))
            .with_context_setup(theme::apply)
            .build_ui(|ui| {
                let area = ui.max_rect();
                let rect = hud.show(ui, area).unwrap();
                assert!(rect.height() > HUD_HEIGHT);
                assert!(rect.left() >= area.left() && rect.right() <= area.right());
            });
        harness.run_steps(3);
        assert!(harness.query_by_label("Decoder errors").is_none());
        harness.get_by_label("Detailed stats").click();
        harness.run_steps(4);
        harness.get_by_label("Decoder errors");
        harness.get_by_label("7");
        harness.get_by_label("Last 60 seconds · sampled once per second");
        harness.get_by_label("Video resyncs");
        harness.get_by_label_contains("RTT · ms");
        harness.get_by_label("RTT is network round-trip time, not input-to-screen latency. Gaps mean no measurement.");
    }

    #[test]
    fn hidden_hud_paints_nothing() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let mut s = sample();
        s.hud_enabled = false;
        let hud = StreamHud::new(StreamHandle::detached(s));
        let mut harness = Harness::new_ui(|ui| {
            let area = ui.max_rect();
            assert!(hud.show(ui, area).is_none());
        });
        harness.run();
        assert!(harness.query_by_label_contains("fps").is_none());
    }
}
