//! Explicit Linux/macOS device storage. Never silently fall back from the wallet.
use std::path::Path;
const ERROR: &str = "Private device credential could not be accessed. Check local file permissions; no credential was uploaded.";

#[cfg(unix)]
fn private_dir(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(ERROR.into()),
    }
    let meta = std::fs::symlink_metadata(path).map_err(|_| ERROR)?;
    if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
        return Err(ERROR.into());
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn load(path: &Path) -> Result<Option<String>, String> {
    use std::{io::Read, os::unix::fs::PermissionsExt};
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ERROR.into()),
    };
    private_dir(path.parent().ok_or(ERROR)?)?;
    if !meta.is_file() || meta.permissions().mode() & 0o077 != 0 || meta.len() > 256 {
        return Err(ERROR.into());
    }
    let mut token = String::new();
    std::fs::File::open(path)
        .map_err(|_| ERROR)?
        .take(257)
        .read_to_string(&mut token)
        .map_err(|_| ERROR)?;
    if !super::valid_token(&token) {
        return Err(ERROR.into());
    }
    Ok(Some(token))
}

#[cfg(unix)]
pub(super) fn save(path: &Path, token: &str) -> Result<(), String> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    if !super::valid_token(token) {
        return Err("Invalid fine-grained GitHub token format".into());
    }
    let parent = path.parent().ok_or(ERROR)?;
    // Only the app data root may need creating; the credential directory is always private.
    std::fs::create_dir_all(parent.parent().ok_or(ERROR)?).map_err(|_| ERROR)?;
    private_dir(parent)?;
    let tmp = path.with_file_name(format!("token-{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|_| ERROR)?;
    let result = file
        .write_all(token.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&tmp, path));
    let _ = std::fs::remove_file(tmp);
    result.map_err(|_| ERROR.into())
}

pub(super) fn remove(path: &Path) -> Result<(), String> {
    // Unlinking a symlink removes only the link, never its target.
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(ERROR.into()),
    }
}
#[cfg(not(unix))]
pub(super) fn load(_: &Path) -> Result<Option<String>, String> {
    Ok(None)
}
#[cfg(not(unix))]
pub(super) fn save(_: &Path, _: &str) -> Result<(), String> {
    Err("Private device credential storage is supported on Linux and macOS".into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    #[test]
    fn persists_across_sessions_replaces_and_removes_with_private_modes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("reporting-auth/token");
        let first = format!("github_pat_{}", "a".repeat(40));
        let second = format!("github_pat_{}", "b".repeat(40));
        assert_eq!(load(&path).unwrap(), None);
        save(&path, &first).unwrap();
        assert_eq!(load(&path).unwrap(), Some(first));
        assert_eq!(
            std::fs::metadata(path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        save(&path, &second).unwrap();
        assert_eq!(load(&path).unwrap(), Some(second));
        remove(&path).unwrap();
        assert_eq!(load(&path).unwrap(), None);
    }
    #[test]
    fn rejects_insecure_directory_file_symlink_and_oversize() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("reporting-auth");
        let path = dir.join("token");
        let token = format!("github_pat_{}", "a".repeat(40));
        save(&path, &token).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(load(&path).is_err());
        assert!(save(&path, &token).is_err());
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load(&path).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&path, "x".repeat(257)).unwrap();
        assert!(load(&path).is_err());
        remove(&path).unwrap();
        let target = root.path().join("other");
        std::fs::write(&target, &token).unwrap();
        symlink(&target, &path).unwrap();
        assert!(load(&path).is_err());
        save(&path, &token).unwrap(); // Atomic replacement never writes through a link.
        assert_eq!(std::fs::read_to_string(&target).unwrap(), token);
        assert!(
            !std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }
}
