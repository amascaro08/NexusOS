// NexusOS — GPL-3.0-only.
//! Bounded, identifier-free observations. Recording is in memory on the existing
//! diagnostics gate; only explicit idle Save/Delete actions touch the separate file.
use crate::{
    profile_matching::Source,
    session_profiles::Values,
    state::{AppSettings, StreamSnapshot},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
};

pub const CAPACITY: usize = 8;
const MAX_BYTES: u64 = 65_536;
const MAX_SECONDS: f64 = 600.0;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Power {
    Ac,
    Battery,
    Unknown,
    Mixed,
}
impl Power {
    fn from_reading(ac: Option<bool>) -> Self {
        match ac {
            Some(true) => Self::Ac,
            Some(false) => Self::Battery,
            None => Self::Unknown,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Ac => "AC",
            Self::Battery => "battery",
            Self::Unknown => "power unavailable",
            Self::Mixed => "mixed/unavailable power",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub source: Source,
    pub power: Power,
    pub requests: Values,
    duration_ms: u32,
    windows: u32,
    fresh: u32,
    stale: u32,
    nacks: u32,
    incomplete: u32,
    queue_drops: u32,
    errors: u32,
    decoded: u64,
    published: u64,
    assembly_gap_ms: Option<u64>,
    decoded_size: Option<(u32, u32)>,
    size_changed: bool,
}
impl Entry {
    fn valid(self) -> bool {
        self.decoded_size
            .is_none_or(|(w, h)| w > 0 && h > 0 && w <= 8192 && h <= 8192)
            && self.requests.validate().is_ok()
            && (30_000..=600_000).contains(&self.duration_ms)
            && (30..=800).contains(&self.windows)
            && self.fresh >= 30
            && self.fresh.checked_add(self.stale) == Some(self.windows)
    }
    pub fn label(self) -> String {
        format!(
            "{} · {} · {} s",
            if self.source == Source::RemotePlay {
                "Remote Play"
            } else {
                "Cloud Gaming"
            },
            self.power.label(),
            self.duration_ms / 1000
        )
    }
    pub fn summary(self) -> [String; 5] {
        let seconds = f64::from(self.duration_ms) / 1000.0;
        let size = self
            .decoded_size
            .map_or_else(|| "size unavailable".into(), |(w, h)| format!("{w}×{h}"));
        [
            format!(
                "Observed {:.1} s · {} fresh / {} stale sampled windows",
                seconds, self.fresh, self.stale
            ),
            format!(
                "Decoded output: {}{} · {:.1} FPS · mailbox publication: {:.1} FPS",
                size,
                if self.size_changed {
                    " (size changed)"
                } else {
                    ""
                },
                self.decoded as f64 / seconds,
                self.published as f64 / seconds
            ),
            format!(
                "Recovery: {} NACKs · {} incomplete frames",
                self.nacks, self.incomplete
            ),
            format!(
                "Decoder: {} queue drops · {} errors",
                self.queue_drops, self.errors
            ),
            format!(
                "Maximum observed AU-release window gap: {} (not display timing)",
                self.assembly_gap_ms
                    .map_or_else(|| "unavailable".into(), |ms| format!("{ms} ms"))
            ),
        ]
    }
}
#[derive(Clone, Copy)]
struct Counters {
    published: u64,
    decoded: u64,
    nacks: u32,
    incomplete: u32,
    queue_drops: u32,
    errors: u32,
}
impl Counters {
    fn from_snapshot(s: &StreamSnapshot) -> Self {
        Self {
            published: s.video_frame_serial,
            decoded: s.decoded_available_serial,
            nacks: s.video_stats.nacks,
            incomplete: s.video_stats.dropped,
            queue_drops: s.decode_stats.dropped_full,
            errors: s.decode_stats.decode_errors,
        }
    }
    fn reset_since(self, p: Self) -> bool {
        self.published < p.published
            || self.decoded < p.decoded
            || self.nacks < p.nacks
            || self.incomplete < p.incomplete
            || self.queue_drops < p.queue_drops
            || self.errors < p.errors
    }
}
struct Run {
    start: f64,
    last: f64,
    previous: Counters,
    entry: Entry,
    sealed: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u8,
    entries: [Option<Entry>; CAPACITY],
}
#[derive(Default)]
pub struct Notebook {
    entries: [Option<Entry>; CAPACITY],
    pub latest: Option<Entry>,
    run: Option<Run>,
    path: Option<PathBuf>,
    pub load_failed: bool,
}
impl Notebook {
    pub fn open(path: Option<PathBuf>) -> Self {
        let mut book = Self {
            path,
            ..Default::default()
        };
        let Some(path) = &book.path else {
            return book;
        };
        let loaded = (|| -> io::Result<Document> {
            let mut bytes = Vec::new();
            fs::File::open(path)?
                .take(MAX_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_BYTES {
                return Err(io::Error::other("history exceeds size limit"));
            }
            let doc: Document = serde_json::from_slice(&bytes)?;
            if doc.version != 1 || doc.entries.iter().flatten().any(|e| !e.valid()) {
                return Err(io::Error::other("unsupported history"));
            }
            Ok(doc)
        })();
        match loaded {
            Ok(doc) => book.entries = doc.entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => book.load_failed = true,
        }
        book
    }
    pub fn persistent(&self) -> bool {
        self.path.is_some()
    }
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = (usize, Entry)> + '_ {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.map(|e| (i, e)))
    }
    pub fn entry(&self, index: usize) -> Option<Entry> {
        self.entries.get(index).copied().flatten()
    }
    pub fn discard_pending(&mut self) {
        self.run = None;
        self.latest = None;
    }
    pub fn idle(&mut self) {
        if let Some(run) = self.run.take() {
            self.latest = run.entry.valid().then_some(run.entry);
        }
    }
    pub fn observe(
        &mut self,
        now: f64,
        s: &StreamSnapshot,
        settings: &AppSettings,
        ac: Option<bool>,
    ) {
        if !settings.intelligence_enabled {
            self.discard_pending();
            return;
        }
        if !s.active || !s.connected() || !s.pipeline_stats_ready {
            self.idle();
            return;
        }
        if !now.is_finite() {
            self.discard_pending();
            return;
        }
        let Ok(requests) = Values::capture(settings) else {
            self.discard_pending();
            return;
        };
        let source = if s.is_home {
            Source::RemotePlay
        } else {
            Source::Cloud
        };
        let power = Power::from_reading(ac);
        let next = Counters::from_snapshot(s);
        if self.run.as_ref().is_some_and(|r| {
            now >= r.last
                && now - r.last < 0.75
                && r.entry.requests == requests
                && r.entry.source == source
        }) {
            return;
        }
        let reset = self.run.as_ref().is_none_or(|r| {
            now < r.last
                || now - r.last > 2.5
                || next.reset_since(r.previous)
                || r.entry.requests != requests
                || r.entry.source != source
        });
        if reset {
            self.latest = None;
            self.run = Some(Run {
                start: now,
                last: now,
                previous: next,
                sealed: false,
                entry: Entry {
                    source,
                    power,
                    requests,
                    duration_ms: 0,
                    windows: 0,
                    fresh: 0,
                    stale: 0,
                    nacks: 0,
                    incomplete: 0,
                    queue_drops: 0,
                    errors: 0,
                    decoded: 0,
                    published: 0,
                    assembly_gap_ms: None,
                    decoded_size: s
                        .decoded_size
                        .filter(|(w, h)| *w > 0 && *h > 0 && *w <= 8192 && *h <= 8192),
                    size_changed: false,
                },
            });
            return;
        }
        let r = self.run.as_mut().unwrap();
        let previous = std::mem::replace(&mut r.previous, next);
        r.last = now;
        if now - r.start > MAX_SECONDS {
            r.sealed = true;
        }
        if r.sealed {
            return;
        }
        let e = &mut r.entry;
        if let Some(size) = s
            .decoded_size
            .filter(|(w, h)| *w > 0 && *h > 0 && *w <= 8192 && *h <= 8192)
        {
            if e.decoded_size.is_some_and(|old| old != size) {
                e.size_changed = true;
            }
            e.decoded_size = Some(size);
        }
        if e.power != power {
            e.power = Power::Mixed;
        }
        e.duration_ms = ((now - r.start) * 1000.0).round() as u32;
        e.windows += 1;
        if next.published > previous.published && next.decoded > previous.decoded {
            e.fresh += 1;
        } else {
            e.stale += 1;
        }
        e.nacks = e.nacks.saturating_add(next.nacks - previous.nacks);
        e.incomplete = e
            .incomplete
            .saturating_add(next.incomplete - previous.incomplete);
        e.queue_drops = e
            .queue_drops
            .saturating_add(next.queue_drops - previous.queue_drops);
        e.errors = e.errors.saturating_add(next.errors - previous.errors);
        e.decoded = e.decoded.saturating_add(next.decoded - previous.decoded);
        e.published = e
            .published
            .saturating_add(next.published - previous.published);
        if s.decode_stats.window_assembly_gap_ms > 0 {
            e.assembly_gap_ms = Some(
                e.assembly_gap_ms
                    .unwrap_or(0)
                    .max(s.decode_stats.window_assembly_gap_ms),
            );
        }
    }
    fn persist(&mut self, entries: [Option<Entry>; CAPACITY]) -> Result<(), &'static str> {
        if let Some(path) = &self.path {
            let result = (|| -> io::Result<()> {
                let parent = path
                    .parent()
                    .ok_or_else(|| io::Error::other("missing parent"))?;
                fs::create_dir_all(parent)?;
                // Exclusive temporary creation avoids following a pre-existing symlink.
                let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
                let mut options = fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let mut file = options.open(&tmp)?;
                let write = (|| -> io::Result<()> {
                    let bytes = serde_json::to_vec(&Document {
                        version: 1,
                        entries,
                    })?;
                    file.write_all(&bytes)?;
                    file.sync_all()?;
                    fs::rename(&tmp, path)
                })();
                if write.is_err() {
                    let _ = fs::remove_file(&tmp);
                }
                write
            })();
            result.map_err(|_| "Could not save observation history. Existing history was kept.")?;
        }
        self.entries = entries;
        self.load_failed = false;
        Ok(())
    }
    pub fn save(&mut self, reviewed: Entry, busy: bool) -> Result<(), &'static str> {
        if busy || self.run.is_some() {
            return Err("Disconnect and finish pending recovery before saving.");
        }
        if self.load_failed {
            return Err("History could not be read. Review Delete all to reset it explicitly.");
        }
        if self.latest != Some(reviewed) || !reviewed.valid() {
            return Err("Observation changed. Review the latest observation again.");
        }
        let mut entries = [None; CAPACITY];
        let mut count = 0;
        for (_, entry) in self.entries() {
            entries[count] = Some(entry);
            count += 1;
        }
        if count == CAPACITY {
            entries.rotate_left(1);
        }
        entries[count.min(CAPACITY - 1)] = Some(reviewed);
        self.persist(entries)?;
        self.latest = None;
        Ok(())
    }
    pub fn delete(
        &mut self,
        index: usize,
        reviewed: Entry,
        busy: bool,
    ) -> Result<(), &'static str> {
        if busy {
            return Err("Disconnect before changing observation history.");
        }
        if self.entry(index) != Some(reviewed) {
            return Err("History changed. Open a fresh review.");
        }
        let mut entries = self.entries;
        entries[index] = None;
        self.persist(entries)
    }
    pub fn clear(&mut self, busy: bool) -> Result<(), &'static str> {
        if busy {
            return Err("Disconnect before changing observation history.");
        }
        self.persist([None; CAPACITY])
    }
}
#[derive(Clone, Copy)]
pub enum ReviewKind {
    Latest(Entry),
    Saved(usize, Entry),
    Clear,
}
pub struct Review {
    pub kind: ReviewKind,
    pub return_focus: Option<egui::Id>,
    pub focus_back: bool,
    pub requests: bool,
    pub error: Option<&'static str>,
    pub metrics: [String; 5],
    pub setup: [String; 5],
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settings() -> AppSettings {
        AppSettings {
            intelligence_enabled: true,
            ..Default::default()
        }
    }
    fn stream() -> StreamSnapshot {
        StreamSnapshot {
            active: true,
            is_home: true,
            pipeline_stats_ready: true,
            lifecycle: nexus_proto::streaming_types::StreamLifecycleState::Connected,
            ..Default::default()
        }
    }
    fn record(book: &mut Notebook, cfg: &AppSettings) -> Entry {
        let mut s = stream();
        for second in 0..=30 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            book.observe(f64::from(second), &s, cfg, Some(true));
        }
        book.idle();
        book.latest.unwrap()
    }
    fn path(name: &str) -> PathBuf {
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        std::env::temp_dir()
            .join(format!(
                "nexus-history-{}-{}-{name}",
                std::process::id(),
                SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ))
            .join("observations.json")
    }
    #[test]
    fn requires_real_duration_fresh_windows_opt_in_and_idle_without_disk_work() {
        let path = path("gate");
        let mut b = Notebook::open(Some(path.clone()));
        let mut s = stream();
        let cfg = settings();
        for n in 0..=30 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            b.observe(f64::from(n) * 0.75, &s, &cfg, None);
        }
        b.idle();
        assert!(
            b.latest.is_none(),
            "30 windows alone cannot shortcut 30 seconds"
        );
        let e = record(&mut b, &cfg);
        assert!(e.valid());
        assert!(e.summary()[4].contains("unavailable"));
        assert!(!path.exists());
        assert!(b.save(e, true).is_err());
        assert!(!path.exists());
        b.observe(50.0, &s, &cfg, None);
        assert!(
            b.latest.is_none(),
            "new segment discards stale unsaved result"
        );
        let disabled = AppSettings::default();
        b.observe(51.0, &s, &disabled, None);
        assert!(b.run.is_none());
        assert!(b.latest.is_none());
    }
    #[test]
    fn counts_counter_deltas_and_stale_windows_without_calling_them_display_freezes() {
        let mut b = Notebook::default();
        let mut s = stream();
        let cfg = settings();
        for n in 0..=35 {
            if !(15..20).contains(&n) {
                s.video_frame_serial += 60;
                s.decoded_available_serial += 60;
            }
            s.video_stats.nacks += 2;
            s.video_stats.dropped += 1;
            if n == 10 {
                s.decode_stats.dropped_full += 3;
                s.decode_stats.decode_errors += 1;
            }
            s.decode_stats.window_assembly_gap_ms = if n == 15 { 415 } else { 17 };
            b.observe(f64::from(n), &s, &cfg, Some(true));
        }
        b.idle();
        let e = b.latest.unwrap();
        assert_eq!((e.fresh, e.stale, e.windows), (30, 5, 35));
        assert_eq!(
            (
                e.nacks,
                e.incomplete,
                e.queue_drops,
                e.errors,
                e.assembly_gap_ms
            ),
            (70, 35, 3, 1, Some(415))
        );
        assert_eq!((e.decoded, e.published), (1800, 1800));
        assert!(e.summary()[4].contains("not display timing"));
    }
    #[test]
    fn discontinuities_restart_instead_of_combining_sessions_or_setups() {
        for cause in 0..6 {
            let mut b = Notebook::default();
            let mut s = stream();
            let mut cfg = settings();
            for n in 0..=29 {
                s.video_frame_serial += 60;
                s.decoded_available_serial += 60;
                b.observe(f64::from(n), &s, &cfg, Some(true));
            }
            let mut now = 30.0;
            match cause {
                0 => now = 33.0,
                1 => now = 1.0,
                2 => s.video_frame_serial = 0,
                3 => s.is_home = false,
                4 => cfg.bitrate_ceiling_kbps = 5000,
                _ => s.video_stats.nacks = 1,
            }
            // Last case resets a recovery counter after an incremented baseline.
            if cause == 5 {
                b.run.as_mut().unwrap().previous.nacks = 4;
            }
            b.observe(now, &s, &cfg, Some(true));
            b.idle();
            assert!(b.latest.is_none(), "cause {cause}");
        }
    }
    #[test]
    fn metadata_does_not_change_setup_and_mixed_or_missing_power_is_explicit() {
        let mut b = Notebook::default();
        let mut s = stream();
        let mut cfg = settings();
        for n in 0..=30 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            cfg.profile_prompts = n % 2 == 0;
            b.observe(
                f64::from(n),
                &s,
                &cfg,
                if n < 15 { Some(true) } else { None },
            );
        }
        b.idle();
        assert_eq!(b.latest.unwrap().power, Power::Mixed);
        let mut b = Notebook::default();
        for n in 0..=30 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            b.observe(f64::from(n), &s, &cfg, None);
        }
        b.idle();
        assert_eq!(b.latest.unwrap().power, Power::Unknown);
    }
    #[test]
    fn caps_collection_and_duplicate_calls_without_unbounded_history() {
        let mut b = Notebook::default();
        let mut s = stream();
        let cfg = settings();
        for n in 0..=10_000 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            b.observe(f64::from(n), &s, &cfg, Some(false));
            b.observe(f64::from(n), &s, &cfg, Some(false));
        }
        b.idle();
        let e = b.latest.unwrap();
        assert_eq!((e.duration_ms, e.windows), (600_000, 600));
        assert_eq!(e.power, Power::Battery);
        assert_eq!(e.decoded, 36_000);
        b.observe(f64::NAN, &s, &cfg, None);
        assert!(b.latest.is_none());
    }
    #[test]
    fn saves_only_reviewed_latest_evicts_oldest_and_survives_restart_privately() {
        let path = path("roundtrip");
        let mut b = Notebook::open(Some(path.clone()));
        let mut cfg = settings();
        for n in 0..10 {
            cfg.bitrate_ceiling_kbps = 1000 + n;
            let e = record(&mut b, &cfg);
            b.save(e, false).unwrap();
            assert!(b.save(e, false).is_err(), "no duplicate save");
        }
        let expected: Vec<_> = b.entries().collect();
        assert_eq!(expected.len(), CAPACITY);
        let reopened = Notebook::open(Some(path.clone()));
        assert_eq!(reopened.entries().collect::<Vec<_>>(), expected);
        assert!(!reopened.load_failed);
        assert_eq!(
            expected[0].1.requests,
            Values::capture(&AppSettings {
                bitrate_ceiling_kbps: 1002,
                ..settings()
            })
            .unwrap()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn deletion_checks_review_and_busy_state_and_fills_capacity_after_holes() {
        let mut b = Notebook::default();
        let cfg = settings();
        let e = record(&mut b, &cfg);
        b.save(e, false).unwrap();
        let index = b.entries().next().unwrap().0;
        assert!(b.delete(index, e, true).is_err());
        assert!(b.delete(99, e, false).is_err());
        b.delete(index, e, false).unwrap();
        assert!(b.entries().next().is_none());
        for _ in 0..8 {
            let e = record(&mut b, &cfg);
            b.save(e, false).unwrap();
        }
        let (index, e) = b.entries().nth(3).unwrap();
        b.delete(index, e, false).unwrap();
        let e = record(&mut b, &cfg);
        b.save(e, false).unwrap();
        assert_eq!(b.entries().count(), 8);
        assert!(b.clear(true).is_err());
        b.clear(false).unwrap();
        assert_eq!(b.entries().count(), 0);
    }
    #[test]
    fn corrupt_oversized_and_future_files_are_preserved_until_explicit_reset() {
        for bytes in [
            b"bad json".to_vec(),
            vec![b' '; MAX_BYTES as usize + 1],
            br#"{"version":2,"entries":[null,null,null,null,null,null,null,null]}"#.to_vec(),
        ] {
            let path = path("invalid");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, &bytes).unwrap();
            let mut b = Notebook::open(Some(path.clone()));
            assert!(b.load_failed);
            let e = record(&mut b, &settings());
            assert!(b.save(e, false).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
            b.clear(false).unwrap();
            assert!(!Notebook::open(Some(path.clone())).load_failed);
            fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }
    #[test]
    fn failed_persistence_keeps_previous_entries_and_unsaved_candidate() {
        let path = path("failure");
        let mut b = Notebook::open(Some(path.clone()));
        let e = record(&mut b, &settings());
        b.save(e, false).unwrap();
        let previous = fs::read(&path).unwrap();
        let e = record(&mut b, &settings());
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, b"preexisting").unwrap();
        assert!(b.save(e, false).is_err());
        assert_eq!(b.latest, Some(e));
        assert_eq!(fs::read(&path).unwrap(), previous);
        assert_eq!(fs::read(&tmp).unwrap(), b"preexisting");
        assert_eq!(b.entries().count(), 1);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn reports_observed_decoded_size_changes_independently_of_requests_and_fsr() {
        let mut b = Notebook::default();
        let mut s = stream();
        let cfg = settings();
        for n in 0..=30 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            s.decoded_size = Some(if n < 15 { (1280, 720) } else { (1920, 1080) });
            s.output_height = 1440;
            b.observe(f64::from(n), &s, &cfg, None);
        }
        b.idle();
        let e = b.latest.unwrap();
        assert_eq!(e.decoded_size, Some((1920, 1080)));
        assert!(e.size_changed);
        assert!(e.summary()[1].contains("1920×1080 (size changed)"));
        assert!(!e.summary()[1].contains("1440"));
        assert_eq!(e.requests, Values::capture(&cfg).unwrap());
    }
    #[test]
    fn private_identifiers_never_enter_the_document_and_invalid_requests_do_not_load() {
        let path = path("privacy");
        let mut b = Notebook::open(Some(path.clone()));
        let mut s = stream();
        let cfg = settings();
        s.title_id = "PRIVATE_TITLE_ID".into();
        s.title_name = "PRIVATE_TITLE".into();
        s.status_text = "PRIVATE_ADDRESS".into();
        for n in 0..=30 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            b.observe(f64::from(n), &s, &cfg, None);
        }
        b.idle();
        let e = b.latest.unwrap();
        b.save(e, false).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("PRIVATE"));
        assert!(!text.contains("token"));
        fs::write(&path, text.replace("\"frameRate\":60", "\"frameRate\":999")).unwrap();
        assert!(Notebook::open(Some(path.clone())).load_failed);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
