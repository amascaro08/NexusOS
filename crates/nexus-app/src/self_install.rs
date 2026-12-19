// NexusOS — GPL-3.0-only.
//! Installing NexusOS from inside the app, so a downloaded AppImage needs no terminal.
//!
//! A freshly downloaded AppImage runs from wherever it was saved. The installer that
//! `--install` runs (packaging/linux/nexusos-install.sh) copies it to
//! `~/.local/share/nexusos/app/NexusOS.AppImage`, adds the menu entry and launcher and,
//! with `--steam`, the Steam shortcut. This module offers the same thing from the UI: it
//! runs the AppImage itself with `--install [--steam]` as a child process off the UI
//! thread and keeps the installer's own last messages for the screen.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;

/// Where the installer puts the application (relative to `$HOME`).
pub const INSTALLED_RELATIVE: &str = ".local/share/nexusos/app/NexusOS.AppImage";

/// What the screens show about installing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstallStatus {
    /// This is a downloaded AppImage that isn't the installed copy: offer to install.
    pub offer: bool,
    /// An install is running.
    pub busy: bool,
    /// The last result: `Ok(message)` or `Err(message)`, in the installer's words.
    pub result: Option<Result<String, String>>,
}

/// The AppImage to install, when this run is a downloaded AppImage that isn't installed.
/// `None` for the installed copy, a recovery copy, Flatpak and development builds.
pub fn uninstalled_appimage() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    if env("FLATPAK_ID").is_some() || env("NEXUSOS_RECOVERY").is_some() {
        return None;
    }
    let appimage = PathBuf::from(env("APPIMAGE")?);
    let home = PathBuf::from(env("HOME")?);
    offer_for(&appimage, &home).then_some(appimage)
}

/// True when `appimage` is not the installed copy under `home`.
fn offer_for(appimage: &Path, home: &Path) -> bool {
    let installed = home.join(INSTALLED_RELATIVE);
    let same = match (appimage.canonicalize(), installed.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => appimage == installed,
    };
    !same
}

/// The installer's own words: its last `==>`, `error:` or `warning:` lines (colour codes
/// removed), so the screen says what happened without a terminal.
pub fn summarise_output(stdout: &str, stderr: &str) -> String {
    let lines: Vec<String> = stdout
        .lines()
        .chain(stderr.lines())
        .map(strip_ansi)
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect();
    let important: Vec<&String> = lines
        .iter()
        .filter(|l| {
            l.starts_with("==>")
                || l.starts_with("error:")
                || l.starts_with("warning:")
                || l.starts_with("Steam is running")
        })
        .collect();
    let picked: Vec<&String> = if important.is_empty() {
        lines.iter().rev().take(2).rev().collect()
    } else {
        important.into_iter().rev().take(3).rev().collect()
    };
    picked
        .iter()
        .map(|l| l.trim_start_matches("==>").trim())
        .collect::<Vec<_>>()
        .join("\n")
}

fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Runs the installer in the background and keeps its status.
pub struct SelfInstaller {
    appimage: Option<PathBuf>,
    status: Arc<Mutex<InstallStatus>>,
}

impl Default for SelfInstaller {
    fn default() -> Self {
        Self::new(uninstalled_appimage())
    }
}

impl SelfInstaller {
    pub fn new(appimage: Option<PathBuf>) -> Self {
        let status = InstallStatus {
            offer: appimage.is_some(),
            ..Default::default()
        };
        Self {
            appimage,
            status: Arc::new(Mutex::new(status)),
        }
    }

    pub fn status(&self) -> InstallStatus {
        self.status.lock().clone()
    }

    /// Installs for this user, and with `steam` also adds the Steam shortcut (Steam must
    /// be closed; the installer says so if it isn't). `repaint` runs when it finishes.
    pub fn start(&self, steam: bool, repaint: Arc<dyn Fn() + Send + Sync>) {
        let Some(appimage) = self.appimage.clone() else {
            return;
        };
        {
            let mut s = self.status.lock();
            if s.busy {
                return;
            }
            s.busy = true;
            s.result = None;
        }
        let status = Arc::clone(&self.status);
        let _ = std::thread::Builder::new()
            .name("nexus-self-install".into())
            .spawn(move || {
                let mut cmd = std::process::Command::new(&appimage);
                cmd.arg("--install");
                if steam {
                    cmd.arg("--steam");
                }
                let result = match cmd.output() {
                    Ok(out) => {
                        let text = summarise_output(
                            &String::from_utf8_lossy(&out.stdout),
                            &String::from_utf8_lossy(&out.stderr),
                        );
                        tracing::info!(target: "App", "self-install (steam: {steam}) exit {:?}: {text}", out.status.code());
                        if out.status.success() {
                            Ok(if text.is_empty() { "NexusOS installed.".into() } else { text })
                        } else {
                            Err(if text.is_empty() { "The installer stopped without a message.".into() } else { text })
                        }
                    }
                    Err(e) => Err(format!("Couldn't start the installer: {e}")),
                };
                let mut s = status.lock();
                s.busy = false;
                // After a successful install this copy is still the download, but the
                // installed one now exists: stop offering.
                if result.is_ok() {
                    s.offer = false;
                }
                s.result = Some(result);
                drop(s);
                repaint();
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_only_for_a_copy_that_is_not_the_installed_one() {
        let home = Path::new("/home/deck");
        assert!(offer_for(
            Path::new("/home/deck/Downloads/NexusOS-v1.AppImage"),
            home
        ));
        assert!(!offer_for(
            Path::new("/home/deck/.local/share/nexusos/app/NexusOS.AppImage"),
            home
        ));
    }

    #[test]
    fn summary_keeps_the_installer_messages_without_colour() {
        let out = "\u{1b}[1;32m==>\u{1b}[0m NexusOS installed. Launch it from your application menu or run: /home/deck/.local/bin/nexusos\n";
        let err = "Steam is running. Exit Steam (or switch to Desktop Mode and quit Steam) and try again.\n";
        let s = summarise_output(out, err);
        assert!(s.starts_with("NexusOS installed."));
        assert!(s.contains("Steam is running"));
        assert!(!s.contains('\u{1b}'));
    }

    #[test]
    fn summary_falls_back_to_the_last_lines() {
        assert_eq!(summarise_output("one\ntwo\nthree\n", ""), "two\nthree");
    }

    #[test]
    fn no_appimage_means_no_offer() {
        let i = SelfInstaller::new(None);
        assert!(!i.status().offer);
        i.start(false, Arc::new(|| {}));
        assert!(!i.status().busy);
    }
}
