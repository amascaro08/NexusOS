// NexusOS — GPL-3.0-only.
//! Lighter streaming: while a stream plays with nothing over it, only a new video frame
//! redraws the window straight away.
//!
//! Many background parts share one "please repaint" callback: the stream snapshot, the
//! input thread, network stats, the platform monitor. Each call used to start a full UI
//! pass (layout, tessellation, GPU submit) at once, so a 60 fps stream ran the UI loop
//! 200 to 380 times a second on the Ally (his Dec 19 log), costing CPU, GPU and battery
//! and competing with video presentation. While the gate is closed, those requests are
//! folded into the next redraw within 33 ms, which a 60 fps stream gives anyway, and a
//! published video frame (marked [`urgent`]) still redraws immediately. Menus, the guide
//! and the stream HUD open the gate, so they stay as responsive as before; input events
//! from winit are not affected at all.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// How long a non-video repaint may wait while the gate is closed.
pub const FOLD_WITHIN: Duration = Duration::from_millis(33);

static CLOSED: AtomicBool = AtomicBool::new(false);
static FOLDED: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static URGENT: Cell<bool> = const { Cell::new(false) };
}

/// Closes the gate while a stream plays with no overlay; opens it otherwise.
pub fn set_streaming_without_overlay(closed: bool) {
    CLOSED.store(closed, Ordering::Relaxed);
}

pub fn closed() -> bool {
    CLOSED.load(Ordering::Relaxed)
}

/// Runs `f` (which calls the shared repaint callback) as an immediate repaint.
pub fn urgent<R>(f: impl FnOnce() -> R) -> R {
    URGENT.with(|u| {
        let before = u.replace(true);
        let r = f();
        u.set(before);
        r
    })
}

/// How the shared repaint callback should act right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repaint {
    Now,
    Within(Duration),
}

pub fn decide() -> Repaint {
    if closed() && !URGENT.with(Cell::get) {
        FOLDED.fetch_add(1, Ordering::Relaxed);
        Repaint::Within(FOLD_WITHIN)
    } else {
        Repaint::Now
    }
}

/// Requests folded since the last call (for the stutter log).
pub fn take_folded() -> u64 {
    FOLDED.swap(0, Ordering::Relaxed)
}

/// The shared repaint callback for `ctx`, gated as above.
pub fn callback(ctx: egui::Context) -> impl Fn() + Send + Sync + 'static {
    move || match decide() {
        Repaint::Now => ctx.request_repaint(),
        Repaint::Within(d) => ctx.request_repaint_after(d),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test owns the global gate so tests running in parallel don't race on it.
    #[test]
    fn gate_folds_only_non_video_repaints_while_closed() {
        set_streaming_without_overlay(false);
        assert_eq!(decide(), Repaint::Now);
        set_streaming_without_overlay(true);
        let _ = take_folded();
        assert_eq!(decide(), Repaint::Within(FOLD_WITHIN));
        assert_eq!(urgent(decide), Repaint::Now);
        // Nested urgent calls restore the outer state.
        urgent(|| urgent(|| ()));
        assert_eq!(decide(), Repaint::Within(FOLD_WITHIN));
        assert_eq!(take_folded(), 2);
        set_streaming_without_overlay(false);
        assert_eq!(decide(), Repaint::Now);
    }
}
