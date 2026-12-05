// NexusOS — GPL-3.0-only.
//! Read-only capacity of the filesystem containing a path; no mount operations.
use std::path::Path;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    pub available: u64,
}
#[cfg(unix)]
#[allow(clippy::useless_conversion)] // libc fields differ in width between Unix targets.
pub fn space(path: &Path) -> Option<Space> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut value = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: a terminated immutable pathname and valid storage for statvfs.
    if unsafe { libc::statvfs(path.as_ptr(), value.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: successful statvfs initialized the complete result.
    let value = unsafe { value.assume_init() };
    let unit = u64::from(value.f_frsize);
    let total = u64::from(value.f_blocks).checked_mul(unit)?;
    let available = u64::from(value.f_bavail).checked_mul(unit)?;
    (unit > 0 && total > 0 && available <= total).then_some(Space { total, available })
}
#[cfg(not(unix))]
pub fn space(_: &Path) -> Option<Space> {
    None
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn reports_current_filesystem_without_inventing_missing_path_capacity() {
        let dir = tempfile::tempdir().unwrap();
        let value = space(dir.path()).unwrap();
        assert!(value.total > 0);
        assert!(value.available <= value.total);
        assert!(space(&dir.path().join("not-present")).is_none());
    }
}
