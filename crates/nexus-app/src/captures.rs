// NexusOS — GPL-3.0-only.
//! Explicit source-frame capture. One bounded job, no idle worker or directory poll.
//! Nothing here is included in diagnostics or uploaded. No title/account metadata.
use nexus_media::Frame;
#[cfg(any(target_os = "linux", test))]
use nexus_media::NativeBuffer;
use parking_lot::RwLock;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const PIXELS: u64 = 3840 * 2160;
const FILE_LIMIT: u64 = 48 * 1024 * 1024;
const RESERVE: u64 = 128 * 1024 * 1024;
const SCAN_LIMIT: usize = 4096;
const PAGE_LIMIT: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Refresh,
    Preview(String),
    Delete(String),
    OpenFolder,
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub bytes: u64,
}
#[derive(Clone, Default)]
pub struct Snapshot {
    pub busy: bool,
    pub loaded: bool,
    pub entries: Arc<Vec<Entry>>,
    pub truncated: bool,
    pub preview: Option<(String, Arc<egui::ColorImage>)>,
    pub message: String,
    /// Incremented only for capture completion (including errors).
    pub completion: u64,
    pub saved: bool,
}
#[derive(Default)]
pub struct Service {
    #[cfg(test)]
    passive_fixture: bool,
    root: Option<PathBuf>,
    snapshot: Arc<RwLock<Snapshot>>,
    busy: Arc<AtomicBool>,
}
impl Service {
    pub fn new() -> Self {
        Self {
            root: directories::UserDirs::new().and_then(|d| {
                d.picture_dir()
                    .map(|p| p.join("NexusOS").join("Screenshots"))
            }),
            ..Default::default()
        }
    }
    #[cfg(test)]
    pub(crate) fn fixture(snapshot: Snapshot) -> Self {
        Self {
            passive_fixture: true,
            snapshot: Arc::new(RwLock::new(snapshot)),
            ..Default::default()
        }
    }
    pub fn completion(&self) -> (u64, bool) {
        let s = self.snapshot.read();
        (s.completion, s.saved)
    }
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.read().clone()
    }
    pub fn command(&self, command: Command, repaint: crate::state::Repaint) {
        // UI fixtures supply a fixed snapshot. Real async I/O is exercised separately;
        // frame stepping must not race an unrelated background fixture completion.
        #[cfg(test)]
        if self.passive_fixture {
            return;
        }
        let _ = self.run(None, Some(command), repaint);
    }
    pub fn save(&self, frame: Arc<Frame>, repaint: crate::state::Repaint) -> bool {
        self.run(Some(frame), None, repaint)
    }
    fn run(
        &self,
        frame: Option<Arc<Frame>>,
        command: Option<Command>,
        repaint: crate::state::Repaint,
    ) -> bool {
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
        {
            return false;
        }
        let root = self.root.clone();
        let snapshot = Arc::clone(&self.snapshot);
        let busy = Arc::clone(&self.busy);
        let capture = frame.is_some();
        {
            let mut s = snapshot.write();
            s.busy = true;
            s.message = "Working…".into();
        }
        let fail_snapshot = Arc::clone(&snapshot);
        let fail_busy = Arc::clone(&busy);
        let done = Arc::clone(&repaint);
        if std::thread::Builder::new().name("nexus-captures".into()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> io::Result<()> {
                let root = root.as_deref().ok_or_else(|| io::Error::other("Pictures directory is unavailable"))?;
                prepare(root)?;
                if let Some(frame) = frame {
                    save(root, &frame)?;
                    snapshot.write().message = "Screenshot saved in Pictures/NexusOS/Screenshots".into();
                } else if let Some(command) = command {
                    match command {
                        Command::Refresh => {},
                        Command::OpenFolder => { open::that(root)?; },
                        Command::Delete(id) => {
                            let path = regular(root, &id)?;
                            fs::remove_file(path)?;
                            snapshot.write().preview = None;
                            snapshot.write().message = "Screenshot deleted".into();
                        },
                        Command::Preview(id) => {
                            let file = read_file(root, &id)?;
                            let mut reader = image::ImageReader::new(std::io::BufReader::new(file));
                            reader.set_format(image::ImageFormat::Png);
                            let mut limits = image::Limits::default();
                            limits.max_image_width = Some(3840);
                            limits.max_image_height = Some(2160);
                            limits.max_alloc = Some(64 * 1024 * 1024);
                            reader.limits(limits);
                            let image = reader.decode().map_err(io::Error::other)?.thumbnail(960, 540).to_rgba8();
                            let size = [image.width() as usize, image.height() as usize];
                            let preview = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
                            snapshot.write().preview = Some((id, Arc::new(preview)));
                        }
                    }
                }
                let (entries, truncated) = list(root)?;
                let mut s = snapshot.write();
                s.entries = Arc::new(entries); s.truncated = truncated; s.loaded = true;
                if s.message == "Working…" { s.message = "Gallery updated".into(); }
                Ok(())
            })).unwrap_or_else(|_| Err(io::Error::other("Capture worker failed")));
            let mut s = snapshot.write();
            if capture { s.saved = result.is_ok(); }
            if let Err(error) = result {
                // Filesystem errors can contain private paths. Keep this local and generic.
                s.message = match error.kind() {
                    io::ErrorKind::PermissionDenied => "Capture access denied. Check Pictures/NexusOS/Screenshots permissions.",
                    _ => "Capture action failed. Check available space and the Pictures/NexusOS/Screenshots folder.",
                }.into();
            }
            if capture { s.completion = s.completion.saturating_add(1); }
            s.busy = false;
            busy.store(false, Ordering::Release);
            drop(s); done();
        }).is_err() {
            let mut s = fail_snapshot.write(); s.busy = false; s.saved = false;
            s.message = "Cannot start capture worker".into();
            if capture { s.completion = s.completion.saturating_add(1); }
            fail_busy.store(false, Ordering::Release); drop(s); repaint();
        }
        true
    }
}
fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "Unsafe capture path")
}
fn prepare(root: &Path) -> io::Result<()> {
    if !root.exists() {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(root)?;
    }
    let meta = fs::symlink_metadata(root)?;
    if !private(&meta, true) {
        return Err(denied());
    }
    Ok(())
}
fn private(meta: &fs::Metadata, directory: bool) -> bool {
    if directory && !meta.file_type().is_dir() || !directory && !meta.file_type().is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid only reads this process's effective user ID.
        if meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o077 != 0
            || (!directory && meta.nlink() != 1)
        {
            return false;
        }
    }
    true
}
fn read_file(root: &Path, id: &str) -> io::Result<File> {
    let path = regular(root, id)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !private(&meta, false) || meta.len() > FILE_LIMIT {
        return Err(denied());
    }
    Ok(file)
}
fn valid(id: &str) -> bool {
    id.starts_with("NexusOS-")
        && id.ends_with(".png")
        && id.len() <= 80
        && id[8..id.len() - 4]
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'-')
        && id.len() > 12
}
fn regular(root: &Path, id: &str) -> io::Result<PathBuf> {
    if !valid(id) {
        return Err(denied());
    }
    let path = root.join(id);
    let meta = fs::symlink_metadata(&path)?;
    if !private(&meta, false) || meta.len() > FILE_LIMIT {
        return Err(denied());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(denied());
        }
    }
    Ok(path)
}
fn list(root: &Path) -> io::Result<(Vec<Entry>, bool)> {
    let mut entries = Vec::new();
    let mut truncated = false;
    for (index, file) in fs::read_dir(root)?.enumerate() {
        if index >= SCAN_LIMIT {
            truncated = true;
            break;
        }
        let file = file?;
        let id = file.file_name().to_string_lossy().into_owned();
        if let Ok(path) = regular(root, &id) {
            entries.push(Entry {
                id,
                bytes: fs::metadata(path)?.len(),
            });
        }
    }
    entries.sort_unstable_by(|a, b| b.id.cmp(&a.id));
    truncated |= entries.len() > PAGE_LIMIT;
    entries.truncate(PAGE_LIMIT);
    Ok((entries, truncated))
}
fn save(root: &Path, frame: &Frame) -> io::Result<()> {
    if frame.width == 0
        || frame.height == 0
        || frame.width > 3840
        || frame.height > 2160
        || u64::from(frame.width) * u64::from(frame.height) > PIXELS
    {
        return Err(io::Error::other("Capture dimensions unsupported"));
    }
    let space = nexus_platform::storage_info::space(root)
        .ok_or_else(|| io::Error::other("Cannot check free space"))?;
    if space.available < RESERVE + PIXELS * 4 {
        return Err(io::Error::other("Insufficient free space"));
    }
    let mut pixels = Vec::new();
    #[cfg(target_os = "linux")]
    if let NativeBuffer::DmaBuf(buffer) = &frame.buf {
        let Some(NativeBuffer::Nv12Cpu {
            y,
            uv,
            y_stride,
            uv_stride,
        }) = buffer.owner.read_nv12()
        else {
            return Err(io::Error::other("Hardware readback failed"));
        };
        crate::ui::stream_view::nv12_to_rgba(
            crate::ui::stream_view::Nv12Planes {
                y: &y,
                uv: &uv,
                y_stride,
                uv_stride,
            },
            frame.width,
            frame.height,
            &frame.color,
            &mut pixels,
        )
        .map_err(io::Error::other)?;
    } else {
        crate::ui::stream_view::convert_frame(frame, &mut pixels).map_err(io::Error::other)?;
    }
    #[cfg(not(target_os = "linux"))]
    crate::ui::stream_view::convert_frame(frame, &mut pixels).map_err(io::Error::other)?;
    let rgba: Vec<u8> = pixels.iter().flat_map(|p| p.to_array()).collect();
    drop(pixels);
    let id = format!(
        "NexusOS-{}.png",
        chrono::Utc::now().format("%Y%m%d-%H%M%S-%9f")
    );
    let temp = root.join(format!(".{id}.tmp"));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    let result = (|| {
        use image::ImageEncoder;
        let mut writer = BufWriter::new(&mut file);
        image::codecs::png::PngEncoder::new(&mut writer)
            .write_image(
                &rgba,
                frame.width,
                frame.height,
                image::ExtendedColorType::Rgba8,
            )
            .map_err(io::Error::other)?;
        writer.flush()?;
        drop(writer);
        file.sync_all()?;
        // Atomic publication without overwriting an existing capture.
        fs::hard_link(&temp, root.join(id))?;
        Ok(())
    })();
    let _ = fs::remove_file(temp);
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    fn frame() -> Frame {
        let now = std::time::Instant::now();
        Frame {
            source: None,
            buf: NativeBuffer::Nv12Cpu {
                y: vec![16, 235, 16, 235],
                uv: vec![128, 128],
                y_stride: 2,
                uv_stride: 2,
            },
            width: 2,
            height: 2,
            color: Default::default(),
            t_received: now,
            t_submitted: now,
            t_decoded: now,
        }
    }
    #[test]
    fn saves_source_png_and_only_lists_owned_names() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("NexusOS");
        prepare(&root).unwrap();
        save(&root, &frame()).unwrap();
        fs::write(root.join("private.png"), "do not touch").unwrap();
        let (entries, truncated) = list(&root).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(!truncated);
        let image = image::open(root.join(&entries[0].id)).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (2, 2));
        assert!(image.get_pixel(0, 0)[0] < 3);
        assert!(image.get_pixel(1, 0)[0] > 250);
        for name in [
            "../private.png",
            "NexusOS-../../x.png",
            "NexusOS-.png",
            "NexusOS-💀.png",
        ] {
            assert!(regular(&root, name).is_err());
        }
        let mut invalid = frame();
        invalid.width = u32::MAX;
        assert!(save(&root, &invalid).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn refuses_symlink_roots_files_and_hardlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("NexusOS");
        prepare(&root).unwrap();
        assert_eq!(
            fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let target = dir.path().join("private");
        fs::write(&target, "private").unwrap();
        symlink(&target, root.join("NexusOS-1.png")).unwrap();
        assert!(regular(&root, "NexusOS-1.png").is_err());
        fs::hard_link(&target, root.join("NexusOS-2.png")).unwrap();
        assert!(regular(&root, "NexusOS-2.png").is_err());
        let alias = dir.path().join("alias");
        symlink(&root, &alias).unwrap();
        assert!(prepare(&alias).is_err());
        assert!(list(&root).unwrap().0.is_empty());
    }
    #[test]
    fn gallery_is_bounded_and_preview_does_not_decode_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..120 {
            fs::write(dir.path().join(format!("NexusOS-{i:04}.png")), []).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for f in fs::read_dir(dir.path()).unwrap() {
                fs::set_permissions(f.unwrap().path(), fs::Permissions::from_mode(0o600)).unwrap();
            }
        }
        let (entries, truncated) = list(dir.path()).unwrap();
        assert_eq!(entries.len(), 100);
        assert!(truncated);
        assert_eq!(entries[0].id, "NexusOS-0119.png");
    }
    #[test]
    fn background_job_completes_preview_and_delete_without_idle_polling() {
        let dir = tempfile::tempdir().unwrap();
        let service = Service {
            root: Some(dir.path().join("captures")),
            ..Default::default()
        };
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let repaint: crate::state::Repaint = Arc::new(move || {
            tx.send(()).unwrap();
        });
        assert!(service.save(Arc::new(frame()), repaint.clone()));
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        let s = service.snapshot();
        assert!(!s.busy);
        assert!(s.saved);
        assert_eq!(s.completion, 1);
        let id = s.entries[0].id.clone();
        service.command(Command::Preview(id.clone()), repaint.clone());
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(service.snapshot().preview.unwrap().0, id);
        service.command(Command::Delete(id), repaint.clone());
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert!(service.snapshot().entries.is_empty());
        assert!(service.snapshot().preview.is_none());
        service.busy.store(true, Ordering::Release);
        assert!(!service.save(Arc::new(frame()), repaint));
        assert!(rx.try_recv().is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn optional_hardware_readback_runs_only_for_explicit_save() {
        use std::sync::atomic::AtomicUsize;
        struct Hardware(Arc<AtomicUsize>);
        impl nexus_media::frame::HwFrame for Hardware {
            fn read_nv12(&self) -> Option<NativeBuffer> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Some(frame().buf)
            }
        }
        let count = Arc::new(AtomicUsize::new(0));
        let plane = || nexus_media::frame::DmaBufPlane {
            fd: File::open("/dev/null").unwrap().into(),
            offset: 0,
            pitch: 2,
            modifier: 0,
        };
        let mut f = frame();
        f.buf = NativeBuffer::DmaBuf(nexus_media::frame::DmaBufFrame {
            y: plane(),
            uv: plane(),
            owner: Arc::new(Hardware(count.clone())),
        });
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("captures");
        prepare(&root).unwrap();
        assert!(list(&root).unwrap().0.is_empty());
        assert_eq!(count.load(Ordering::Relaxed), 0);
        save(&root, &f).unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert_eq!(list(&root).unwrap().0.len(), 1);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn malformed_preview_finishes_with_safe_error_and_preserves_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("captures");
        prepare(&root).unwrap();
        let id = "NexusOS-1.png";
        let path = root.join(id);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&path).unwrap().write_all(b"not png").unwrap();
        let service = Service {
            root: Some(root),
            ..Default::default()
        };
        let (tx, rx) = std::sync::mpsc::channel();
        service.command(
            Command::Preview(id.into()),
            Arc::new(move || {
                tx.send(()).unwrap();
            }),
        );
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert!(!service.snapshot().busy);
        assert!(service.snapshot().preview.is_none());
        assert!(path.exists());
        assert!(
            !service
                .snapshot()
                .message
                .contains(dir.path().to_str().unwrap())
        );
    }
}
