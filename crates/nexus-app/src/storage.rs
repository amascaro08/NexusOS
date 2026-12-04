// NexusOS — GPL-3.0-only.
//! Review-first cleanup of recognised regenerable artwork files only.
//! No recursion, symlink following, credentials, settings, logs or captures.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const LIMIT: usize = 4096;
#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub recognised_files: usize,
    pub recognised_bytes: u64,
    pub skipped_entries: usize,
    pub truncated: bool,
}
#[derive(Debug)]
struct Entry {
    name: PathBuf,
    size: u64,
    modified: SystemTime,
    identity: (u64, u64),
}
#[derive(Debug)]
pub struct Plan {
    root: PathBuf,
    identity: (u64, u64),
    entries: Vec<Entry>,
    pub summary: Summary,
}
#[derive(Debug, Default, Clone)]
pub struct Outcome {
    pub removed: usize,
    pub bytes: u64,
    pub skipped: usize,
}
fn identity(meta: &fs::Metadata) -> (u64, u64) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        (0, 0)
    }
}
fn recognised(name: &str) -> bool {
    let Some(key) = name.get(..40) else {
        return false;
    };
    if !key
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return false;
    }
    let rest = &name[40..];
    if rest == ".img" {
        return true;
    }
    let Some(size) = rest
        .strip_prefix('-')
        .and_then(|s| s.strip_suffix(".thumb"))
    else {
        return false;
    };
    let Some((width, height)) = size.split_once('x') else {
        return false;
    };
    [width, height].into_iter().all(|s| {
        !s.is_empty()
            && s.len() <= 5
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u32>().is_ok_and(|n| n > 0 && n <= 16384)
    })
}
impl Plan {
    pub fn review(root: &Path) -> Result<Self, String> {
        let meta = fs::symlink_metadata(root)
            .map_err(|_| "Artwork cache is not present or cannot be inspected")?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err("Artwork cleanup refuses a symlink or non-directory cache".into());
        }
        let root = root
            .canonicalize()
            .map_err(|_| "Cannot resolve the artwork cache")?;
        let mut plan = Self {
            root,
            identity: identity(&meta),
            entries: Vec::new(),
            summary: Summary::default(),
        };
        for (index, item) in fs::read_dir(&plan.root)
            .map_err(|_| "Cannot inspect artwork cache")?
            .enumerate()
        {
            if index == LIMIT {
                plan.summary.truncated = true;
                break;
            }
            let Ok(entry) = item else {
                plan.summary.skipped_entries += 1;
                continue;
            };
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                plan.summary.skipped_entries += 1;
                continue;
            };
            let name = entry.file_name();
            let valid = name.to_str().is_some_and(recognised)
                && meta.is_file()
                && !meta.file_type().is_symlink();
            let Ok(modified) = meta.modified() else {
                plan.summary.skipped_entries += 1;
                continue;
            };
            if !valid {
                plan.summary.skipped_entries += 1;
                continue;
            }
            plan.entries.push(Entry {
                name: name.into(),
                size: meta.len(),
                modified,
                identity: identity(&meta),
            });
            plan.summary.recognised_files += 1;
            plan.summary.recognised_bytes =
                plan.summary.recognised_bytes.saturating_add(meta.len());
        }
        Ok(plan)
    }
    /// Consume a reviewed plan once. Only unchanged ordinary files can be unlinked.
    /// `allowed` withdraws permission when a stream starts while cleanup is queued.
    pub fn execute(self, allowed: impl Fn() -> bool) -> Result<Outcome, String> {
        let root =
            fs::symlink_metadata(&self.root).map_err(|_| "Cache changed; review cleanup again")?;
        if !root.is_dir() || root.file_type().is_symlink() || identity(&root) != self.identity {
            return Err("Cache changed; review cleanup again".into());
        }
        let mut out = Outcome::default();
        for entry in self.entries {
            if !allowed() {
                return Err("Cleanup stopped because streaming started. Already removed artwork remains regenerable.".into());
            }
            let path = self.root.join(entry.name);
            let unchanged = fs::symlink_metadata(&path).is_ok_and(|meta| {
                meta.is_file()
                    && !meta.file_type().is_symlink()
                    && meta.len() == entry.size
                    && meta.modified().ok() == Some(entry.modified)
                    && identity(&meta) == entry.identity
            });
            if unchanged && fs::remove_file(path).is_ok() {
                out.removed += 1;
                out.bytes = out.bytes.saturating_add(entry.size);
            } else {
                out.skipped += 1;
            }
        }
        Ok(out)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const ART: &str = "0123456789abcdef0123456789abcdef01234567.img";
    #[test]
    fn review_and_cleanup_only_unchanged_recognised_artwork() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(ART), b"cache").unwrap();
        fs::write(root.join("tokens.json"), b"keep").unwrap();
        fs::create_dir(root.join("nested")).unwrap();
        fs::write(root.join("nested").join(ART), b"keep").unwrap();
        let plan = Plan::review(root).unwrap();
        assert_eq!(plan.summary.recognised_bytes, 5);
        assert_eq!(plan.summary.recognised_files, 1);
        let out = plan.execute(|| true).unwrap();
        assert_eq!(out.removed, 1);
        assert!(root.join("tokens.json").exists());
        assert!(root.join("nested").join(ART).exists());
    }
    #[test]
    fn modified_files_and_activity_changes_are_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(ART);
        fs::write(&path, b"old").unwrap();
        let plan = Plan::review(dir.path()).unwrap();
        fs::write(&path, b"new-longer").unwrap();
        let out = plan.execute(|| true).unwrap();
        assert_eq!(out.skipped, 1);
        let plan = Plan::review(dir.path()).unwrap();
        assert!(plan.execute(|| false).is_err());
        assert!(path.exists());
    }
    #[cfg(unix)]
    #[test]
    fn cache_and_entry_symlinks_never_delete_targets_or_new_roots() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cache");
        fs::create_dir(&root).unwrap();
        let target = dir.path().join("private");
        fs::write(&target, b"keep").unwrap();
        symlink(&target, root.join(ART)).unwrap();
        assert_eq!(
            Plan::review(&root)
                .unwrap()
                .execute(|| true)
                .unwrap()
                .removed,
            0
        );
        assert!(target.exists());
        let plan = Plan::review(&root).unwrap();
        fs::rename(&root, dir.path().join("old")).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(root.join(ART), b"new").unwrap();
        assert!(plan.execute(|| true).is_err());
        assert!(root.join(ART).exists());
        let link = dir.path().join("link");
        symlink(&root, &link).unwrap();
        assert!(Plan::review(&link).is_err());
    }
    #[test]
    fn names_and_scan_memory_are_bounded() {
        for name in [
            "../foo.img",
            "tokens.json",
            "éééééééééééééééééééé.img",
            "0123456789abcdef0123456789abcdef01234567-99999x2.thumb",
        ] {
            assert!(!recognised(name));
        }
        assert!(recognised(
            "0123456789abcdef0123456789abcdef01234567-256x256.thumb"
        ));
        let dir = tempfile::tempdir().unwrap();
        for n in 0..LIMIT + 1 {
            fs::write(dir.path().join(format!("{n:040x}.img")), b"x").unwrap();
        }
        let plan = Plan::review(dir.path()).unwrap();
        assert!(plan.summary.truncated);
        assert_eq!(plan.entries.len(), LIMIT);
    }
}
