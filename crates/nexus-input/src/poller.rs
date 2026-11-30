//! Background sampling of the controller for a UI (outside a stream).
//!
//! [`GamepadPoller`] samples the process's [`SharedGamepad`] on its own thread, keeps
//! the latest sample and wakes the UI only when there is something to react to, so an
//! idle window is not redrawn at the polling rate. While paused it leaves the controller
//! to the stream's input thread, which reads the same [`SharedGamepad`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nexus_proto::input::gamepad::RawGamepadState;
use parking_lot::{Condvar, Mutex};

use crate::native::SharedGamepad;
use crate::source::NativeGamepadSample;

/// Sample period while the UI owns the controller.
const POLL_INTERVAL: Duration = Duration::from_millis(16);

/// Whether a controller state holds input the UI reacts to (a pressed navigation
/// button, a deflected stick). Analog noise below that must not wake the UI.
pub type Engaged = fn(&RawGamepadState) -> bool;

#[derive(Default)]
struct Shared {
    sample: Mutex<NativeGamepadSample>,
    lifecycle: Mutex<Lifecycle>,
    changed: Condvar,
    /// Wake on every change, not only on engaged input (a live controller view).
    live: AtomicBool,
}

#[derive(Default)]
struct Lifecycle {
    paused: bool,
    stop: bool,
}

/// Samples the controller on a background thread; see the module documentation.
pub struct GamepadPoller {
    shared: Arc<Shared>,
}

impl GamepadPoller {
    /// Starts the thread reading `pad`. `wake` asks the UI for a frame; `engaged` tells
    /// input the UI reacts to from noise.
    pub fn spawn(
        pad: SharedGamepad,
        wake: impl Fn() + Send + 'static,
        engaged: Engaged,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let thread_shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("ui-gamepad".into())
            .spawn(move || run(&thread_shared, &|| pad.sample(), &wake, engaged))?;
        Ok(Self { shared })
    }

    /// A function returning the latest sample, usable from another thread (it does not
    /// keep the poller running).
    pub fn sampler(&self) -> impl Fn() -> NativeGamepadSample + Send + 'static {
        let shared = Arc::clone(&self.shared);
        move || shared.sample.lock().clone()
    }

    /// The latest sample ("not connected" while paused).
    pub fn sample(&self) -> NativeGamepadSample {
        self.shared.sample.lock().clone()
    }

    /// Pauses sampling while a stream reads the controller.
    pub fn set_paused(&self, paused: bool) {
        let mut state = self.shared.lifecycle.lock();
        if state.paused != paused {
            state.paused = paused;
            self.shared.changed.notify_one();
        }
    }

    /// Wake on every change of the controller state (a live controller view).
    pub fn set_live(&self, live: bool) {
        self.shared.live.store(live, Ordering::Relaxed);
    }
}

impl Drop for GamepadPoller {
    fn drop(&mut self) {
        self.shared.lifecycle.lock().stop = true;
        self.shared.changed.notify_one();
    }
}

/// What a new sample means for the UI, given the one it replaces.
fn should_wake(
    previous: &NativeGamepadSample,
    sample: &NativeGamepadSample,
    engaged: Engaged,
    live: bool,
) -> bool {
    if previous == sample {
        return false;
    }
    let now_engaged = engaged(&sample.state);
    // Connection, buttons and crossing the engagement threshold always matter; other
    // changes (stick travel, trigger pull) only while engaged or watched live.
    previous.connected != sample.connected
        || previous.state.buttons != sample.state.buttons
        || engaged(&previous.state) != now_engaged
        || now_engaged
        || live
}

fn run(
    shared: &Shared,
    sample: &dyn Fn() -> NativeGamepadSample,
    wake: &dyn Fn(),
    engaged: Engaged,
) {
    let mut sampling = false;
    loop {
        let mut state = shared.lifecycle.lock();
        while state.paused && !state.stop {
            if std::mem::take(&mut sampling) {
                *shared.sample.lock() = NativeGamepadSample::default();
            }
            // The streaming worker owns input. Resume and Drop signal this wait;
            // no periodic wakeup is needed to check the same paused flag.
            shared.changed.wait(&mut state);
        }
        if state.stop {
            break;
        }
        drop(state);
        sampling = true;
        let sample = sample();
        let live = shared.live.load(Ordering::Relaxed);
        let woke = {
            let mut current = shared.sample.lock();
            let woke = should_wake(&current, &sample, engaged, live);
            *current = sample;
            woke
        };
        if woke {
            wake();
        }
        let mut state = shared.lifecycle.lock();
        if !state.paused && !state.stop {
            // Retain the active sampling interval, but interrupt it immediately
            // for pause/shutdown rather than waiting for the next poll.
            shared.changed.wait_for(&mut state, POLL_INTERVAL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_proto::input::models::{GamepadButtons, Vec2};

    fn sample(buttons: GamepadButtons, stick_x: f32) -> NativeGamepadSample {
        NativeGamepadSample {
            connected: true,
            name: "Test Pad".into(),
            state: RawGamepadState {
                buttons,
                left_thumb: Vec2::new(stick_x, 0.0),
                ..RawGamepadState::default()
            },
        }
    }

    fn stick_engaged(state: &RawGamepadState) -> bool {
        state.left_thumb.x.abs() > 0.5
    }

    #[test]
    fn pause_resume_and_drop_interrupt_waits_without_sampling_while_paused() {
        let shared = Arc::new(Shared::default());
        let poller = GamepadPoller {
            shared: shared.clone(),
        };
        poller.set_paused(true);
        let (sampled_tx, sampled_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let worker_shared = shared.clone();
        let worker = std::thread::spawn(move || {
            run(
                &worker_shared,
                &|| {
                    sampled_tx.send(()).unwrap();
                    release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
                    sample(GamepadButtons::NONE, 0.0)
                },
                &|| {},
                stick_engaged,
            )
        });
        assert!(sampled_rx.recv_timeout(Duration::from_millis(30)).is_err());
        poller.set_paused(false);
        sampled_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        // Pause during an in-flight sample. Once it completes there must be no
        // further backend reads until explicitly resumed.
        poller.set_paused(true);
        release_tx.send(()).unwrap();
        assert!(sampled_rx.recv_timeout(Duration::from_millis(30)).is_err());
        poller.set_paused(false);
        sampled_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        poller.set_paused(true);
        release_tx.send(()).unwrap();
        assert!(sampled_rx.recv_timeout(Duration::from_millis(30)).is_err());
        drop(poller);
        worker.join().unwrap();
    }

    #[test]
    fn only_input_the_ui_reacts_to_wakes_it() {
        let rest = sample(GamepadButtons::NONE, 0.0);
        let noise = sample(GamepadButtons::NONE, 0.05);
        let pushed = sample(GamepadButtons::NONE, 0.9);
        let pressed = sample(GamepadButtons::A, 0.0);

        assert!(!should_wake(&rest, &rest, stick_engaged, true), "unchanged");
        assert!(
            !should_wake(&rest, &noise, stick_engaged, false),
            "stick noise"
        );
        assert!(should_wake(&rest, &noise, stick_engaged, true), "live view");
        assert!(should_wake(&rest, &pushed, stick_engaged, false), "engaged");
        assert!(
            should_wake(&pushed, &rest, stick_engaged, false),
            "released"
        );
        assert!(should_wake(&rest, &pressed, stick_engaged, false), "button");
        assert!(
            should_wake(&NativeGamepadSample::default(), &rest, stick_engaged, false),
            "connected"
        );
    }
}
