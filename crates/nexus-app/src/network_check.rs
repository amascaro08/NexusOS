// NexusOS — GPL-3.0-only.
//! Explicit passive streaming check. Reuses five unique one-second pipeline
//! windows; creates no probes, downloads, worker threads, timers or stored identifiers.
use crate::state::StreamSnapshot;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Observing,
    Complete,
    Interrupted,
}
#[derive(Debug, Clone, Copy)]
struct Counters {
    window: u64,
    packets: u32,
    missing: u32,
    nacks: u32,
    decoder_drops: u32,
    generation: Option<u32>,
}
#[derive(Debug, Default)]
pub struct NetworkCheck {
    pub state: State,
    pub samples: u8,
    pub packets: u64,
    pub missing: u64,
    pub nack_items: u64,
    pub decoder_drops: u64,
    pub assembly_max_ms: Option<f64>,
    previous: Option<Counters>,
    next: f64,
}
impl NetworkCheck {
    pub fn start(&mut self, now: f64, stream: &StreamSnapshot) {
        *self = Self::default();
        if !stream.connected() || !stream.pipeline_stats_ready || !now.is_finite() {
            return;
        }
        self.state = State::Observing;
        self.next = now + 1.0;
        self.previous = Some(Self::counters(stream));
    }
    fn counters(s: &StreamSnapshot) -> Counters {
        Counters {
            window: s.decode_stats.window_id,
            packets: s.video_stats.packets,
            missing: s.video_stats.lost_packets,
            nacks: s.video_stats.nacks,
            decoder_drops: s.decode_stats.dropped_full,
            generation: s.decode_stats.last_decode_input.map(|i| i.generation),
        }
    }
    pub fn observe(&mut self, now: f64, stream: &StreamSnapshot) {
        if self.state != State::Observing || !now.is_finite() {
            return;
        }
        if !stream.connected() || !stream.pipeline_stats_ready {
            self.state = State::Interrupted;
            return;
        }
        let current = Self::counters(stream);
        let previous = self.previous.unwrap();
        if current.window < previous.window
            || current.packets < previous.packets
            || current.missing < previous.missing
            || current.nacks < previous.nacks
            || current.decoder_drops < previous.decoder_drops
            || matches!((previous.generation, current.generation), (Some(a), Some(b)) if a != b)
        {
            self.state = State::Interrupted;
            return;
        }
        if now < self.next || current.window == previous.window {
            return;
        }
        // The UI being absent for several seconds must not manufacture five samples.
        self.next = now + 1.0;
        self.samples += 1;
        self.packets += u64::from(current.packets - previous.packets);
        self.missing += u64::from(current.missing - previous.missing);
        self.nack_items += u64::from(current.nacks - previous.nacks);
        self.decoder_drops += u64::from(current.decoder_drops - previous.decoder_drops);
        let assembly = stream.decode_stats.packet_assembly;
        if assembly.samples > 0 && assembly.max_ms.is_finite() && assembly.max_ms >= 0.0 {
            self.assembly_max_ms = Some(self.assembly_max_ms.unwrap_or(0.0).max(assembly.max_ms));
        }
        self.previous = Some(current);
        if self.samples == 5 {
            self.state = State::Complete;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stream() -> StreamSnapshot {
        StreamSnapshot {
            pipeline_stats_ready: true,
            lifecycle: nexus_proto::streaming_types::StreamLifecycleState::Connected,
            ..Default::default()
        }
    }
    #[test]
    fn check_needs_real_unique_windows_and_preserves_network_vs_decoder_evidence() {
        let mut s = stream();
        let mut c = NetworkCheck::default();
        c.start(0.0, &s);
        c.observe(10.0, &s);
        assert_eq!(c.samples, 0);
        for i in 1..=5 {
            s.decode_stats.window_id = i;
            s.video_stats.packets += 100;
            s.video_stats.lost_packets += 2;
            s.video_stats.nacks += 1;
            s.decode_stats.dropped_full += 3;
            c.observe(10.0 + i as f64, &s);
            c.observe(10.0 + i as f64, &s);
        }
        assert_eq!(c.state, State::Complete);
        assert_eq!(
            (
                c.samples,
                c.packets,
                c.missing,
                c.nack_items,
                c.decoder_drops
            ),
            (5, 500, 10, 5, 15)
        );
        assert_eq!(s.video_stats.packets, 500);
    }
    #[test]
    fn reconnect_counter_reset_or_unavailable_stream_requires_a_new_check() {
        let mut s = stream();
        s.video_stats.packets = 100;
        let mut c = NetworkCheck::default();
        c.start(0.0, &s);
        s.video_stats.packets = 0;
        c.observe(1.0, &s);
        assert_eq!(c.state, State::Interrupted);
        s.lifecycle = nexus_proto::streaming_types::StreamLifecycleState::Disconnected;
        c.start(2.0, &s);
        assert_eq!(c.state, State::Idle);
        s.lifecycle = nexus_proto::streaming_types::StreamLifecycleState::Connected;
        c.start(3.0, &s);
        s.pipeline_stats_ready = false;
        c.observe(4.0, &s);
        assert_eq!(c.state, State::Interrupted);
    }
}
