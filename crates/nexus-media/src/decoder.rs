//! Port of the decoder interface of `qt/src/streaming/H264Decoder.h` (as the
//! [`VideoDecoder`] trait) and of `qt/src/streaming/VideoFrameMailbox.{h,cpp}` (as the
//! lock-free [`FrameMailbox`]).
//!
//! The Qt mailbox was a mutex-protected "latest frame" slot plus a queued `invokeMethod`
//! wake-up to the GUI thread. Here the slot is a `triple_buffer` (lock-free, latest-wins)
//! and the wake-up is the caller's business (`egui::Context::request_repaint`), see
//! docs/archive/PORTING_PLAN.md section 4.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::Result;
use crate::frame::Frame;

/// Where decoded frames go. Called on the decoder's output thread, so it must be quick:
/// push into a mailbox and request a repaint.
pub type FrameSink = Box<dyn FnMut(Frame) + Send>;

/// An H.264 access-unit decoder. One instance per stream; not `Sync`, lives on the
/// decode thread. Output is delivered asynchronously through the [`FrameSink`] given at
/// construction.
pub trait VideoDecoder: Send {
    /// Decodes one complete Annex-B access unit as produced by `VideoJitterBuffer`.
    /// `t_received` is the ordered jitter-release/enqueue instant (carried into the frame
    /// for the latency HUD).
    ///
    /// Returns `Err(BadData)` / `Err(WaitingForParameterSets)` when the caller should
    /// request a keyframe; other errors are fatal for the stream.
    fn decode(&mut self, au: &[u8], t_received: Instant) -> Result<()>;

    /// Optional source-aware entry point. Backends must explicitly preserve the
    /// association; the default never guesses identity from callback order.
    fn decode_traced(
        &mut self,
        au: &[u8],
        t_received: Instant,
        _source: Option<crate::SourceTiming>,
    ) -> Result<()> {
        self.decode(au, t_received)
    }

    /// Drains pending asynchronous output and drops decoder state (the Qt `reset()`).
    /// Pending frames are still delivered to the sink before this returns.
    fn flush(&mut self);
}

/// Observable native callback boundaries. Encoding is not queue submission or display.
#[derive(Clone, Copy)]
pub enum FrameStage {
    Published,
    Consumed,
    GpuPrepared,
}
/// Metadata only: no pixel access or extra frame retention. Must return quickly;
/// the app observer uses bounded try_send only.
pub type FrameObserver =
    Arc<dyn Fn(FrameStage, Option<crate::SourceTiming>, Option<Duration>) + Send + Sync>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MailboxStats {
    pub published: u64,
    pub consumed: u64,
    pub overwritten: u64,
    pub cleared_unread: u64,
    pub stale_rejected: u64,
    pub stale_render_skipped: u64,
}

#[derive(Default)]
struct MailboxState {
    generation: Arc<AtomicU32>,
    guarded: AtomicBool,
    published: AtomicU64,
    consumed: AtomicU64,
    overwritten: AtomicU64,
    cleared_unread: AtomicU64,
    stale_rejected: AtomicU64,
    stale_render_skipped: AtomicU64,
}

/// Cheap generation check shared by mailbox and render callbacks. Unknown identity
/// keeps the existing behaviour; it must not be assigned an invented generation.
#[derive(Clone)]
pub struct FrameGuard(Arc<MailboxState>);
impl FrameGuard {
    pub fn is_current(&self, frame: &Frame) -> bool {
        !self.0.guarded.load(Ordering::Acquire)
            || frame
                .source
                .is_none_or(|s| s.generation == self.0.generation.load(Ordering::Acquire))
    }
    pub fn reject_stale_render(&self, frame: &Frame) -> bool {
        if self.is_current(frame) {
            return false;
        }
        self.0.stale_render_skipped.fetch_add(1, Ordering::Relaxed);
        true
    }
    pub fn stats(&self) -> MailboxStats {
        let s = &self.0;
        MailboxStats {
            published: s.published.load(Ordering::Relaxed),
            consumed: s.consumed.load(Ordering::Relaxed),
            overwritten: s.overwritten.load(Ordering::Relaxed),
            cleared_unread: s.cleared_unread.load(Ordering::Relaxed),
            stale_rejected: s.stale_rejected.load(Ordering::Relaxed),
            stale_render_skipped: s.stale_render_skipped.load(Ordering::Relaxed),
        }
    }
}

#[derive(Clone)]
struct MailboxEntry {
    frame: Arc<Frame>,
    ready_at: Instant,
}

/// Latest-frame hand-off between the decode thread (writer) and the render thread
/// (reader). Port of `VideoFrameMailbox`: "at most one frame and one wakeup are retained
/// even when the GUI temporarily stops processing events".
///
/// Retention bound: the mailbox holds **at most one frame**, the newest pending one. A
/// `triple_buffer` would normally also keep the previously published frame in the
/// producer's private slot; the writer clears that slot right after publishing, so a
/// superseded frame is released by the next `submit`, like the C++ `m_native = frame`
/// overwrite. [`MailboxReader::take_latest`] moves the frame out, so a delivered frame is
/// owned by the reader alone (the Qt signal receiver's copy). [`MailboxWriter::clear`]
/// releases the pending frame but, like the C++, leaves the "new frame" flag set: the next
/// poll finds nothing or the new stream's first frame.
pub struct FrameMailbox;
impl FrameMailbox {
    pub fn open() -> (MailboxWriter, MailboxReader) {
        Self::open_observed(None)
    }
    pub fn open_observed(observer: Option<FrameObserver>) -> (MailboxWriter, MailboxReader) {
        let (input, output) = triple_buffer::triple_buffer(&None);
        let guard = FrameGuard(Arc::new(MailboxState::default()));
        (
            MailboxWriter {
                input,
                guard: guard.clone(),
                observer: observer.clone(),
                last_was_frame: false,
            },
            MailboxReader {
                output,
                guard,
                observer,
            },
        )
    }
}

pub struct MailboxWriter {
    input: triple_buffer::Input<Option<MailboxEntry>>,
    guard: FrameGuard,
    observer: Option<FrameObserver>,
    last_was_frame: bool,
}
impl MailboxWriter {
    /// Enable native decoder generation checks and share the exact reset counter.
    pub fn generation_guard(&self) -> Arc<AtomicU32> {
        self.guard.0.guarded.store(true, Ordering::Release);
        Arc::clone(&self.guard.0.generation)
    }
    pub fn submit(&mut self, frame: Frame) {
        self.submit_checked(frame);
    }
    /// Returns false for verified stale output, without publishing or waking the UI.
    pub fn submit_checked(&mut self, frame: Frame) -> bool {
        self.submit_arc_checked(Arc::new(frame))
    }
    pub fn submit_arc(&mut self, frame: Arc<Frame>) {
        self.submit_arc_checked(frame);
    }
    fn submit_arc_checked(&mut self, frame: Arc<Frame>) -> bool {
        if !self.guard.is_current(&frame) {
            self.guard.0.stale_rejected.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let source = frame.source;
        self.publish(Some(MailboxEntry {
            frame,
            ready_at: Instant::now(),
        }));
        self.guard.0.published.fetch_add(1, Ordering::Relaxed);
        if let Some(observer) = &self.observer {
            observer(FrameStage::Published, source, None);
        }
        true
    }
    pub fn clear(&mut self) {
        self.publish(None);
    }
    pub fn into_sink(mut self) -> FrameSink {
        Box::new(move |frame| self.submit(frame))
    }
    fn publish(&mut self, value: Option<MailboxEntry>) {
        let is_frame = value.is_some();
        *self.input.input_buffer_mut() = value;
        // The library's atomic exchange tells us whether the previous publication
        // was unread. A pending clear marker is not a discarded video frame.
        let unread = self.input.publish();
        if unread && self.last_was_frame {
            let counter = if is_frame {
                &self.guard.0.overwritten
            } else {
                &self.guard.0.cleared_unread
            };
            counter.fetch_add(1, Ordering::Relaxed);
        }
        self.last_was_frame = is_frame;
        *self.input.input_buffer_mut() = None;
    }
}

pub struct MailboxReader {
    output: triple_buffer::Output<Option<MailboxEntry>>,
    guard: FrameGuard,
    observer: Option<FrameObserver>,
}
impl MailboxReader {
    pub fn has_new(&self) -> bool {
        self.output.updated()
    }
    pub fn stats(&self) -> MailboxStats {
        self.guard.stats()
    }
    pub fn frame_guard(&self) -> FrameGuard {
        self.guard.clone()
    }
    pub fn observer(&self) -> Option<FrameObserver> {
        self.observer.clone()
    }
    fn observe(&self, entry: &MailboxEntry) {
        self.guard.0.consumed.fetch_add(1, Ordering::Relaxed);
        if let Some(observer) = &self.observer {
            observer(
                FrameStage::Consumed,
                entry.frame.source,
                Some(entry.ready_at.elapsed()),
            );
        }
    }
    /// Move out a newly published picture, or None for no change/clear/stale output.
    pub fn take_latest(&mut self) -> Option<Arc<Frame>> {
        if !self.output.update() {
            return None;
        }
        let entry = self.output.output_buffer_mut().take()?;
        if !self.guard.is_current(&entry.frame) {
            self.guard.0.stale_rejected.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        self.observe(&entry);
        Some(entry.frame)
    }
    /// Latest retained picture; only a newly acquired publication is observed.
    pub fn latest(&mut self) -> Option<Arc<Frame>> {
        let updated = self.output.update();
        let entry = self.output.output_buffer().as_ref()?;
        if !self.guard.is_current(&entry.frame) {
            self.output.output_buffer_mut().take();
            self.guard.0.stale_rejected.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        if updated {
            self.observe(entry);
        }
        Some(Arc::clone(&entry.frame))
    }
}

// The reader lives on the render thread, the writer on the decode thread.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<MailboxWriter>();
    assert_send::<MailboxReader>();
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{ColorInfo, NativeBuffer};
    use std::sync::Weak;
    use std::time::Duration;

    fn frame(tag: u8) -> Frame {
        let now = Instant::now();
        Frame {
            source: None,
            buf: NativeBuffer::Nv12Cpu {
                y: vec![tag; 4],
                uv: vec![tag; 2],
                y_stride: 2,
                uv_stride: 2,
            },
            width: 2,
            height: 2,
            color: ColorInfo::default(),
            t_received: now,
            t_submitted: now,
            t_decoded: now,
        }
    }

    fn tag_of(frame: &Frame) -> u8 {
        frame.nv12_planes().map(|(y, ..)| y[0]).unwrap_or(0)
    }

    fn released(frames: &[Weak<Frame>]) -> usize {
        frames.iter().filter(|w| w.strong_count() == 0).count()
    }

    #[test]
    fn overwrites_consumption_and_clear_markers_are_distinct() {
        let (mut writer, mut reader) = FrameMailbox::open();
        writer.submit(frame(1));
        writer.submit(frame(2));
        assert!(reader.latest().is_some());
        assert!(reader.latest().is_some()); // redraw is not another acquisition
        assert_eq!(reader.stats().consumed, 1);
        assert_eq!(reader.stats().overwritten, 1);
        writer.submit(frame(3));
        writer.clear();
        writer.clear();
        writer.submit(frame(4)); // pending clear marker is not a lost frame
        assert!(reader.take_latest().is_some());
        assert!(reader.take_latest().is_none());
        assert_eq!(
            reader.stats(),
            MailboxStats {
                published: 4,
                consumed: 2,
                overwritten: 1,
                cleared_unread: 1,
                stale_rejected: 0,
                stale_render_skipped: 0,
            }
        );
    }

    #[test]
    fn known_old_generations_are_hidden_at_publish_and_cached_read_boundaries() {
        let (mut writer, mut reader) = FrameMailbox::open();
        let generation = writer.generation_guard();
        let mut known = frame(1);
        known.source = Some(crate::SourceTiming {
            input_id: 1,
            generation: 0,
            rtp_timestamp: 1,
            first_packet_ms: 0,
            complete_ms: 1,
            emitted_ms: 2,
        });
        writer.submit(known);
        assert!(reader.latest().is_some());
        generation.fetch_add(1, Ordering::AcqRel);
        assert!(
            reader.latest().is_none(),
            "cached old picture must not survive reset"
        );
        let mut late = frame(2);
        late.source = Some(crate::SourceTiming {
            input_id: 2,
            generation: 0,
            rtp_timestamp: 2,
            first_packet_ms: 0,
            complete_ms: 1,
            emitted_ms: 2,
        });
        assert!(!writer.submit_checked(late));
        assert_eq!(reader.stats().published, 1);
        assert_eq!(reader.stats().stale_rejected, 2);
        writer.submit(frame(3)); // missing identity retains the existing fallback
        assert!(reader.latest().is_some());
    }

    #[test]
    fn concurrent_overwrite_counts_balance_after_the_final_acquisition() {
        let (mut writer, mut reader) = FrameMailbox::open();
        let done = Arc::new(AtomicBool::new(false));
        let finished = Arc::clone(&done);
        let producer = std::thread::spawn(move || {
            for i in 0..1000 {
                writer.submit(frame(i as u8));
            }
            finished.store(true, Ordering::Release);
        });
        while !done.load(Ordering::Acquire) {
            reader.latest();
            std::thread::yield_now();
        }
        producer.join().unwrap();
        reader.latest();
        let stats = reader.stats();
        assert_eq!(stats.published, 1000);
        assert_eq!(stats.consumed + stats.overwritten, stats.published);
        assert_eq!(stats.cleared_unread, 0);
    }

    #[test]
    fn observer_only_records_new_acquisitions_and_measured_residence() {
        let observed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let copy = Arc::clone(&observed);
        let observer: FrameObserver = Arc::new(move |stage, _, duration| {
            copy.lock()
                .unwrap()
                .push((matches!(stage, FrameStage::Consumed), duration.is_some()));
        });
        let (mut writer, mut reader) = FrameMailbox::open_observed(Some(observer));
        writer.submit(frame(1));
        reader.latest();
        reader.latest();
        writer.clear();
        reader.latest();
        assert_eq!(
            *observed.lock().unwrap(),
            vec![(false, false), (true, true)]
        );
    }

    #[test]
    fn mailbox_starts_empty() {
        let (_writer, mut reader) = FrameMailbox::open();
        assert!(!reader.has_new());
        assert!(reader.take_latest().is_none());
        assert!(reader.latest().is_none());
    }

    #[test]
    fn mailbox_keeps_only_the_latest_frame() {
        let (mut writer, mut reader) = FrameMailbox::open();
        writer.submit(frame(1));
        writer.submit(frame(2));
        writer.submit(frame(3));
        assert!(reader.has_new());
        let latest = reader.take_latest().expect("a frame");
        assert_eq!(tag_of(&latest), 3);
        // Nothing new until the next submit, and the taken frame has left the mailbox.
        assert!(!reader.has_new());
        assert!(reader.take_latest().is_none());
        assert!(reader.latest().is_none());
        writer.submit(frame(4));
        assert_eq!(tag_of(&reader.take_latest().expect("new frame")), 4);
    }

    #[test]
    fn latest_peeks_without_removing_the_frame() {
        let (mut writer, mut reader) = FrameMailbox::open();
        writer.submit(frame(5));
        assert_eq!(tag_of(&reader.latest().expect("frame")), 5);
        assert!(!reader.has_new(), "latest consumes the new-frame flag");
        assert_eq!(tag_of(&reader.latest().expect("still there")), 5);
        assert!(reader.take_latest().is_none(), "not new any more");
        writer.submit(frame(6));
        assert_eq!(tag_of(&reader.take_latest().expect("new frame")), 6);
        assert!(reader.latest().is_none());
    }

    #[test]
    fn mailbox_clear_drops_pending_frame() {
        let (mut writer, mut reader) = FrameMailbox::open();
        writer.submit(frame(9));
        writer.clear();
        assert!(reader.take_latest().is_none());
        assert!(reader.latest().is_none());
    }

    #[test]
    fn mailbox_sink_feeds_reader_across_threads() {
        let (writer, mut reader) = FrameMailbox::open();
        let mut sink = writer.into_sink();
        let producer = std::thread::spawn(move || {
            for i in 1..=50u8 {
                sink(frame(i));
            }
        });
        producer.join().expect("producer thread");
        let latest = reader.take_latest().expect("the last published frame");
        assert_eq!(tag_of(&latest), 50);
        assert_eq!(
            Arc::strong_count(&latest),
            1,
            "the reader owns the taken frame"
        );
    }

    #[test]
    fn mailbox_submit_arc_shares_the_frame() {
        let (mut writer, mut reader) = FrameMailbox::open();
        let shared = Arc::new(frame(7));
        writer.submit_arc(Arc::clone(&shared));
        let got = reader.take_latest().expect("frame");
        assert!(Arc::ptr_eq(&got, &shared));
        assert_eq!(got.decode_latency(), Duration::ZERO);
    }

    /// Port of `TestVideoFrameMailbox::slowConsumerReceivesOnlyLatestFrame`.
    #[test]
    fn slow_consumer_receives_only_latest_frame() {
        let (mut writer, mut reader) = FrameMailbox::open();
        let producer = std::thread::spawn(move || {
            for i in 0..100u8 {
                writer.submit(frame(i));
            }
            writer
        });
        let mut writer = producer.join().expect("producer thread");
        // The consumer has not polled yet: exactly one wake-up with the latest frame.
        assert!(reader.has_new());
        let first = reader.take_latest().expect("one delivery");
        assert_eq!(tag_of(&first), 99);
        assert!(
            reader.take_latest().is_none(),
            "no second delivery for the batch"
        );
        writer.submit(frame(0));
        assert!(
            reader.take_latest().is_some(),
            "the next submit wakes the consumer again"
        );
    }

    /// Port of `TestVideoFrameMailbox::nativeFramesStayBoundedAndReleaseOnClear`: at most
    /// one frame is retained, the delivered frame is owned by the consumer, `clear`
    /// releases the pending one.
    #[test]
    fn native_frames_stay_bounded_and_release_on_clear() {
        let (mut writer, mut reader) = FrameMailbox::open();
        let mut frames: Vec<Weak<Frame>> = Vec::new();
        for i in 0..100u8 {
            let shared = Arc::new(frame(i));
            frames.push(Arc::downgrade(&shared));
            writer.submit_arc(shared);
        }
        assert_eq!(released(&frames), 99);
        let latest = reader.take_latest().expect("one delivery");
        assert_eq!(tag_of(&latest), 99);
        assert!(reader.take_latest().is_none());
        drop(latest);
        assert_eq!(released(&frames), 100);

        let extra = Arc::new(frame(0));
        frames.push(Arc::downgrade(&extra));
        writer.submit_arc(extra);
        writer.clear();
        assert!(reader.take_latest().is_none(), "the wake-up finds no frame");
        assert_eq!(released(&frames), 101);
    }

    /// Port of `TestVideoFrameMailbox::clearAndDestroyCancelPendingFrames`.
    #[test]
    fn clear_and_destroy_cancel_pending_frames() {
        let (mut writer, mut reader) = FrameMailbox::open();
        writer.submit(frame(1));
        writer.clear();
        assert!(reader.take_latest().is_none());
        assert!(reader.latest().is_none());

        let (mut writer, reader) = FrameMailbox::open();
        let pending = Arc::new(frame(2));
        let weak = Arc::downgrade(&pending);
        writer.submit_arc(pending);
        drop(writer);
        assert_eq!(weak.strong_count(), 1, "still reachable through the reader");
        drop(reader);
        assert_eq!(
            weak.strong_count(),
            0,
            "destroying the mailbox releases the frame"
        );
    }
}
