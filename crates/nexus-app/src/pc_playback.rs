// NexusOS — GPL-3.0-only.
//! Native PC media adapter. Uses the application's existing bounded DecodeThread,
//! mailbox/pacer/renderer and Opus/AudioOutput rather than a second media frontend.
//! This module does not own UI state or expose keys/URLs to reports.
use crossbeam_channel::Receiver;
use nexus_media::{AudioOutput, OpusDecoder};
use nexus_pcstream::{
    client::Client,
    native::{self, AudioFormat, AudioSink, Event, Session},
    store,
};
use nexus_proto::video_jitter::AccessUnitTiming;
use nexus_stream::decode_thread::{DecodeFeedback, DecodeThread, SubmitOutcome};
use parking_lot::Mutex;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

pub type Stats = crate::state::PcTransportStats;
#[derive(Default)]
struct MediaCounters {
    queue_full: AtomicU64,
    unavailable: AtomicU64,
    gated: AtomicU64,
    audio_errors: AtomicU64,
    audio_busy: AtomicU64,
}
struct Audio {
    output: Arc<Mutex<AudioOutput>>,
    decoder: Option<OpusDecoder>,
    format: Option<AudioFormat>,
    pcm: Vec<i16>,
    counters: Arc<MediaCounters>,
}
impl AudioSink for Audio {
    fn configure(&mut self, format: AudioFormat) -> bool {
        if format.sample_rate != 48000
            || format.channels != 2
            || ![120, 240, 480, 960, 1920, 2880, 5760].contains(&format.samples_per_frame)
        {
            return false;
        }
        let decoder = OpusDecoder::new(format.sample_rate, format.channels);
        if !decoder.is_valid() {
            return false;
        }
        // Allocate once during setup, covering libopus's maximum 120 ms stereo frame.
        self.pcm = Vec::with_capacity(5760 * 2);
        self.decoder = Some(decoder);
        self.format = Some(format);
        true
    }
    fn packet(&mut self, packet: Option<&[u8]>) {
        let (Some(decoder), Some(format)) = (&mut self.decoder, self.format) else {
            return;
        };
        self.pcm.clear();
        let decoded = match packet {
            Some(bytes) => decoder.decode(bytes, &mut self.pcm),
            None => decoder.conceal(format.samples_per_frame as usize, &mut self.pcm),
        };
        if decoded == 0 {
            self.counters.audio_errors.fetch_add(1, Ordering::Relaxed);
            return;
        }
        if let Some(mut output) = self.output.try_lock() {
            output.push(&self.pcm, format.sample_rate, format.channels);
        } else {
            self.counters.audio_busy.fetch_add(1, Ordering::Relaxed);
        }
    }
}
pub struct Playback {
    pub session: Session,
    pub error: Receiver<String>,
    decoder: Arc<DecodeThread>,
    waiting: Arc<AtomicBool>,
    counters: Arc<MediaCounters>,
    last_keyframe: Option<Instant>,
    keyframes: u64,
}
impl Playback {
    /// Called by the stream-host worker, after it has closed the previous provider
    /// and reset the shared decoder generation. All disk/network work runs in the
    /// native session's preparation worker and is cancellable during requests.
    pub fn spawn(
        root: PathBuf,
        host_id: String,
        app_id: u32,
        decoder: Arc<DecodeThread>,
        output: Arc<Mutex<AudioOutput>>,
    ) -> Result<Self, &'static str> {
        if host_id.len() != 32
            || !host_id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || app_id == 0
        {
            return Err("Invalid saved PC app");
        }
        let (errors, error) = crossbeam_channel::bounded(1);
        let waiting = Arc::new(AtomicBool::new(true));
        let callback_waiting = Arc::clone(&waiting);
        let counters = Arc::new(MediaCounters::default());
        let video_counters = Arc::clone(&counters);
        let video_decoder = Arc::clone(&decoder);
        let video: native::VideoSink =
            Box::new(move |bytes: &[u8], timing: native::VideoTiming| {
                if callback_waiting.load(Ordering::Acquire) && !timing.keyframe {
                    video_counters.gated.fetch_add(1, Ordering::Relaxed);
                    return false;
                }
                let source = AccessUnitTiming {
                    rtp_timestamp: timing.rtp_timestamp,
                    first_packet_ms: timing.receive_us / 1000,
                    complete_ms: timing.enqueue_us / 1000,
                    emitted_ms: timing.callback_us / 1000,
                };
                match video_decoder.submit_observed(bytes, Instant::now(), Some(source)) {
                    SubmitOutcome::Accepted => {
                        if timing.keyframe {
                            callback_waiting.store(false, Ordering::Release);
                        }
                        true
                    }
                    SubmitOutcome::DroppedFull => {
                        video_counters.queue_full.fetch_add(1, Ordering::Relaxed);
                        callback_waiting.store(true, Ordering::Release);
                        false
                    }
                    SubmitOutcome::Unavailable => {
                        video_counters.unavailable.fetch_add(1, Ordering::Relaxed);
                        false
                    }
                }
            });
        let session = Session::spawn(
            move |cancel| {
                let prepare = || -> Result<native::StartConfig, String> {
                    if cancel.load(Ordering::Acquire) {
                        return Err("PC connection cancelled".into());
                    }
                    let identity = store::identity(&root).map_err(|e| e.to_string())?;
                    let hosts = store::hosts(&root, &identity).map_err(|e| e.to_string())?;
                    let host = hosts
                        .iter()
                        .find(|host| host.id == host_id)
                        .ok_or("Saved PC no longer exists; choose a paired PC again")?;
                    Client::new(&identity, &cancel)
                        .launch(host, app_id, host.preferences)
                        .map(|launch| launch.into_native())
                        .map_err(|e| e.to_string())
                };
                let result = prepare();
                if let Err(message) = &result {
                    let _ = errors.try_send(message.clone());
                }
                result
            },
            video,
            Box::new(Audio {
                output,
                decoder: None,
                format: None,
                pcm: Vec::new(),
                counters: Arc::clone(&counters),
            }),
        )?;
        Ok(Self {
            session,
            error,
            decoder,
            waiting,
            counters,
            last_keyframe: None,
            keyframes: 0,
        })
    }
    /// Drain decoder feedback only while PC owns the shared media path. Repeated
    /// errors coalesce into at most one explicit recovery request per 500 ms.
    pub fn feedback(&mut self, now: Instant) -> DecodeFeedback {
        let feedback = self.decoder.take_feedback();
        if feedback.want_keyframe {
            self.waiting.store(true, Ordering::Release);
            if self.last_keyframe.is_none_or(|last| {
                now.saturating_duration_since(last) >= Duration::from_millis(500)
            }) && self.session.controller.request_keyframe()
            {
                self.last_keyframe = Some(now);
                self.keyframes += 1;
            }
        }
        feedback
    }
    pub fn stats(&self) -> Stats {
        let native = &self.session.counters;
        Stats {
            decoder_submitted: native.video_submitted.load(Ordering::Relaxed),
            decoder_queue_full: self.counters.queue_full.load(Ordering::Relaxed),
            decoder_unavailable: self.counters.unavailable.load(Ordering::Relaxed),
            recovery_gated: self.counters.gated.load(Ordering::Relaxed),
            audio_decode_errors: self.counters.audio_errors.load(Ordering::Relaxed),
            audio_output_busy: self.counters.audio_busy.load(Ordering::Relaxed),
            audio_concealment_requests: native.audio_concealments.load(Ordering::Relaxed),
            callback_panics: native.callback_panics.load(Ordering::Relaxed),
            keyframe_requests: self.keyframes,
        }
    }
    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.session.events.try_iter()
    }
    pub fn cancel(&self) {
        self.session.cancel();
    }
    pub fn finished(&self) -> bool {
        self.session.is_finished()
    }
    /// Join only on the host worker once finished, or during host teardown. Native
    /// stop invalidates controller tokens and joins callback workers before return.
    pub fn join(&mut self) {
        self.session.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct NoDevice;
    impl nexus_media::AudioBackend for NoDevice {
        fn open(
            &mut self,
            _: nexus_media::PcmFormat,
            _: nexus_media::PcmSource,
        ) -> nexus_media::Result<Box<dyn nexus_media::OutputStream>> {
            Err(nexus_media::Error::Unsupported("test device disabled"))
        }
    }
    #[test]
    fn stereo_setup_preallocates_and_plc_uses_the_negotiated_frame_duration() {
        let output = Arc::new(Mutex::new(AudioOutput::with_backend(Box::new(NoDevice))));
        let counters = Arc::new(MediaCounters::default());
        let mut audio = Audio {
            output: Arc::clone(&output),
            decoder: None,
            format: None,
            pcm: Vec::new(),
            counters: Arc::clone(&counters),
        };
        assert!(!audio.configure(AudioFormat {
            sample_rate: 48000,
            channels: 6,
            samples_per_frame: 240
        }));
        let format = AudioFormat {
            sample_rate: 48000,
            channels: 2,
            samples_per_frame: 240,
        };
        assert!(audio.configure(format));
        let capacity = audio.pcm.capacity();
        audio.packet(None);
        assert_eq!(audio.pcm.len(), 480);
        assert_eq!(audio.pcm.capacity(), capacity);
        let lock = output.lock();
        audio.packet(None);
        assert_eq!(counters.audio_busy.load(Ordering::Relaxed), 1);
        drop(lock);
        assert_eq!(counters.audio_errors.load(Ordering::Relaxed), 0);
    }
}
