//! Port of qt/src/streaming/InputQueue.{h,cpp}
//!
//! Coalesces polled controller frames between flush intervals (125 Hz in the
//! input crate) into one input packet, mirroring the browser client's input
//! queue. Polled frames are coalesced per gamepad index (latest wins);
//! injected one-shot frames are kept in order and emitted ahead of the polled
//! ones; timing metadata is appended as-is.

use super::models::{FrameTimingMetadata, GamepadInputFrame, KeyboardFrame, MouseFrame};
use super::packet;

/// The two `InputQueue` calls the input channel makes: `makeInitialMetadata()`
/// on open and `flush()` on every tick. Stands in for the `InputQueue*` the C++
/// `InputChannel` held, so the channel can be driven by a fake in tests.
pub trait InputPacketSource {
    /// `InputQueue::makeInitialMetadata`: the ClientMetadata packet sent when the
    /// input channel opens.
    fn make_initial_metadata(&mut self, now_ms: u64) -> Vec<u8>;
    /// `InputQueue::flush`: a packet with every queued frame, or `None` when empty.
    fn flush(&mut self, now_ms: u64) -> Option<Vec<u8>>;
}

/// Accumulates input frames between flush intervals.
#[derive(Debug, Default, Clone)]
pub struct InputQueue {
    sequence: u32,
    injected: Vec<GamepadInputFrame>,
    pending: Vec<GamepadInputFrame>,
    timing: Vec<FrameTimingMetadata>,
    /// Native mouse reports; consecutive moves with the same buttons are merged.
    mouse: Vec<MouseFrame>,
    /// Native key changes, in order (never coalesced, so no press is lost).
    keyboard: Vec<KeyboardFrame>,
}

impl InputQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores the latest polled frame per controller until the next flush.
    pub fn enqueue_gamepad_frame(&mut self, frame: GamepadInputFrame) {
        if let Some(slot) = self
            .pending
            .iter_mut()
            .rev()
            .find(|pending| pending.gamepad_index == frame.gamepad_index)
        {
            *slot = frame;
            return;
        }
        self.pending.push(frame);
    }

    /// Appends a synthetic frame without coalescing (one-shot button taps).
    pub fn enqueue_injected_gamepad_frame(&mut self, frame: GamepadInputFrame) {
        self.injected.push(frame);
    }

    /// Queues renderer timing metadata to piggyback on the next packet.
    pub fn enqueue_timing_frame(&mut self, frame: FrameTimingMetadata) {
        self.timing.push(frame);
    }

    /// Queues a native mouse report. Relative movement and wheel since the last queued
    /// report are added together while the held buttons stay the same, so a fast mouse
    /// can't overflow a packet; a button change starts a new report.
    pub fn enqueue_mouse_frame(&mut self, frame: MouseFrame) {
        if let Some(last) = self.mouse.last_mut()
            && last.buttons == frame.buttons
            && !last.absolute
            && !frame.absolute
        {
            last.dx = last.dx.saturating_add(frame.dx);
            last.dy = last.dy.saturating_add(frame.dy);
            last.wheel_x = last.wheel_x.saturating_add(frame.wheel_x);
            last.wheel_y = last.wheel_y.saturating_add(frame.wheel_y);
            return;
        }
        self.mouse.push(frame);
    }

    /// Queues a native key change.
    pub fn enqueue_keyboard_frame(&mut self, frame: KeyboardFrame) {
        self.keyboard.push(frame);
    }

    /// Builds a packet with every queued frame and clears the queue.
    /// `None` when nothing was queued (the sequence number still advances, as in C++).
    pub fn flush(&mut self, now_ms: u64) -> Option<Vec<u8>> {
        let sequence = self.next_sequence();
        let mut gamepad_frames = std::mem::take(&mut self.injected);
        gamepad_frames.append(&mut self.pending);
        let timing_frames = std::mem::take(&mut self.timing);
        let mouse_frames = std::mem::take(&mut self.mouse);
        let keyboard_frames = std::mem::take(&mut self.keyboard);

        if gamepad_frames.is_empty()
            && timing_frames.is_empty()
            && mouse_frames.is_empty()
            && keyboard_frames.is_empty()
        {
            return None;
        }

        Some(packet::input_packet(
            sequence,
            &gamepad_frames,
            &timing_frames,
            &mouse_frames,
            &keyboard_frames,
            now_ms,
        ))
    }

    /// The ClientMetadata packet sent when the input channel opens.
    pub fn make_initial_metadata(&mut self, now_ms: u64) -> Vec<u8> {
        packet::client_metadata(self.next_sequence(), 1, now_ms)
    }

    /// Returns the current sequence number and advances it (wrapping at `u32::MAX`).
    pub fn next_sequence(&mut self) -> u32 {
        let sequence = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);
        sequence
    }

    /// True when a flush would produce a packet.
    pub fn has_pending(&self) -> bool {
        !(self.injected.is_empty()
            && self.pending.is_empty()
            && self.timing.is_empty()
            && self.mouse.is_empty()
            && self.keyboard.is_empty())
    }
}

impl InputPacketSource for InputQueue {
    fn make_initial_metadata(&mut self, now_ms: u64) -> Vec<u8> {
        InputQueue::make_initial_metadata(self, now_ms)
    }

    fn flush(&mut self, now_ms: u64) -> Option<Vec<u8>> {
        InputQueue::flush(self, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::models::GamepadButtons;

    // --- tst_inputqueue.cpp --------------------------------------------------

    #[test]
    fn empty_flush_returns_nothing() {
        let mut queue = InputQueue::new();
        assert!(queue.flush(0).is_none());
    }

    #[test]
    fn coalesces_same_gamepad() {
        let mut queue = InputQueue::new();
        let first = GamepadInputFrame {
            gamepad_index: 0,
            buttons: GamepadButtons::A,
            ..GamepadInputFrame::default()
        };
        let second = GamepadInputFrame {
            gamepad_index: 0,
            buttons: GamepadButtons::B,
            ..GamepadInputFrame::default()
        };
        queue.enqueue_gamepad_frame(first);
        queue.enqueue_gamepad_frame(second);

        let packet = queue.flush(0).expect("packet");
        // One gamepad frame only, carrying the latest state (B).
        assert_eq!(packet[14], 1);
        assert_eq!(packet[15], 0);
        assert_eq!(packet[16], (GamepadButtons::B.bits() & 0xFF) as u8);
    }

    #[test]
    fn sequence_advances() {
        let mut queue = InputQueue::new();
        let metadata = queue.make_initial_metadata(0);
        assert_eq!(packet::sequence_of(&metadata), 0);

        queue.enqueue_gamepad_frame(GamepadInputFrame::default());
        let packet = queue.flush(0).expect("packet");
        assert_eq!(packet::sequence_of(&packet), 1);
    }

    #[test]
    fn injected_frames_are_prepend() {
        let mut queue = InputQueue::new();
        let injected = GamepadInputFrame {
            gamepad_index: 0,
            buttons: GamepadButtons::MENU,
            ..GamepadInputFrame::default()
        };
        let polled = GamepadInputFrame {
            gamepad_index: 1,
            buttons: GamepadButtons::A,
            ..GamepadInputFrame::default()
        };

        queue.enqueue_injected_gamepad_frame(injected);
        queue.enqueue_gamepad_frame(polled);
        let packet = queue.flush(0).expect("packet");
        // Two gamepad frames; the injected frame comes first.
        assert_eq!(packet[14], 2);
        assert_eq!(packet[15], 0);
        assert_eq!(packet[38], 1);
    }

    // --- additional coverage (no Qt counterpart) ----------------------------

    #[test]
    fn empty_flush_still_consumes_a_sequence_number() {
        let mut queue = InputQueue::new();
        assert!(queue.flush(0).is_none());
        queue.enqueue_gamepad_frame(GamepadInputFrame::default());
        let packet = queue.flush(0).expect("packet");
        assert_eq!(packet::sequence_of(&packet), 1);
    }

    #[test]
    fn injected_frames_are_not_coalesced() {
        let mut queue = InputQueue::new();
        let tap = GamepadInputFrame {
            gamepad_index: 0,
            buttons: GamepadButtons::NEXUS,
            ..GamepadInputFrame::default()
        };
        queue.enqueue_injected_gamepad_frame(tap);
        queue.enqueue_injected_gamepad_frame(GamepadInputFrame::default());
        let packet = queue.flush(0).expect("packet");
        assert_eq!(packet[14], 2);
    }

    #[test]
    fn timing_frames_alone_produce_a_metadata_packet() {
        let mut queue = InputQueue::new();
        assert!(!queue.has_pending());
        queue.enqueue_timing_frame(FrameTimingMetadata::default());
        assert!(queue.has_pending());
        let packet = queue.flush(42).expect("packet");
        assert_eq!(packet::report_type_of(&packet), 1);
        assert_eq!(packet.len(), packet::HEADER_SIZE + 1 + 28);
        assert!(!queue.has_pending());
        assert!(queue.flush(43).is_none());
    }

    #[test]
    fn flush_clears_every_bucket() {
        let mut queue = InputQueue::new();
        queue.enqueue_injected_gamepad_frame(GamepadInputFrame::default());
        queue.enqueue_gamepad_frame(GamepadInputFrame::default());
        queue.enqueue_timing_frame(FrameTimingMetadata::default());
        let packet = queue.flush(0).expect("packet");
        assert_eq!(packet::report_type_of(&packet), 3);
        assert!(queue.flush(0).is_none());
    }

    #[test]
    fn mouse_moves_merge_until_the_buttons_change_and_keys_keep_their_order() {
        use crate::input::models::mouse_buttons::LEFT;
        use crate::input::packet::{HEADER_SIZE, ReportType, report_type_of};
        let mut queue = InputQueue::new();
        let step = MouseFrame {
            dx: 2,
            dy: -1,
            ..MouseFrame::default()
        };
        queue.enqueue_mouse_frame(step);
        queue.enqueue_mouse_frame(step);
        queue.enqueue_mouse_frame(MouseFrame {
            buttons: LEFT,
            ..MouseFrame::default()
        });
        for (vkey, pressed) in [(0x57, true), (0x57, false)] {
            queue.enqueue_keyboard_frame(KeyboardFrame { vkey, pressed });
        }
        assert!(queue.has_pending());
        let packet = queue.flush(0).expect("packet");
        assert_eq!(
            report_type_of(&packet),
            (ReportType::MOUSE | ReportType::KEYBOARD).bits()
        );
        let body = &packet[HEADER_SIZE..];
        assert_eq!(body[0], 2, "two mouse reports: merged move, then the click");
        assert_eq!(i32::from_le_bytes(body[1..5].try_into().unwrap()), 4);
        assert_eq!(i32::from_le_bytes(body[5..9].try_into().unwrap()), -2);
        let keys = &body[1 + 2 * 18..];
        assert_eq!(keys, &[2, 2, 1, 0x57, 2, 0, 0x57]);
        assert!(!queue.has_pending());
        assert!(queue.flush(1).is_none());
    }
}
