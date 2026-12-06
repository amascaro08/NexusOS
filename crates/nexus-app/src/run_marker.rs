// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! "NexusOS didn't close normally last time."
//!
//! A small marker file is written when the dashboard starts and removed on a normal
//! exit. If it is still there at the next start, the previous run ended without
//! shutting down — a crash (panic or signal), being killed, or power loss — and Home
//! offers to save logs. The marker holds only the start time; nothing is uploaded.

use std::path::{Path, PathBuf};

const FILE: &str = "running";

/// `$XDG_STATE_HOME/nexusos` (or `~/.local/state/nexusos`).
pub fn state_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/state")))
        .map(|d| d.join("nexusos"))
}

/// Marks this run as started. Returns whether the previous run ended abnormally.
pub fn start_in(dir: &Path, now_unix: u64) -> bool {
    let path = dir.join(FILE);
    let previous_unclean = path.is_file();
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&path, now_unix.to_string());
    previous_unclean
}

/// Marks this run as ended normally.
pub fn finish_in(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(FILE));
}

pub fn start() -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    state_dir().is_some_and(|d| start_in(&d, now))
}

pub fn finish() {
    if let Some(d) = state_dir() {
        finish_in(&d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_a_run_that_did_not_finish() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!start_in(dir.path(), 1), "first ever start is clean");
        finish_in(dir.path());
        assert!(!start_in(dir.path(), 2), "previous run finished");
        // No finish: e.g. a crash.
        assert!(start_in(dir.path(), 3), "previous run did not finish");
        finish_in(dir.path());
        assert!(!dir.path().join(FILE).exists());
    }
}
