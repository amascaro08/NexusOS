// NexusOS — nexus-diagnostics
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Log rotation and sanitised diagnostic reports.
//!
//! [`sanitize`] removes anything that could identify the user or grant access before
//! text leaves the device: bearer/XBL tokens, JWTs and other long opaque tokens, e-mail
//! addresses, Xbox user ids (XUIDs), console ids, IP addresses and home-directory
//! usernames. It errs on the side of over-redaction.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

/// Rotates `path` when it is larger than `max_bytes`: `log` → `log.1` → … → `log.{keep}`.
pub fn rotate(path: &Path, keep: usize, max_bytes: u64) -> io::Result<bool> {
    let Ok(meta) = fs::metadata(path) else {
        return Ok(false);
    };
    if meta.len() <= max_bytes || keep == 0 {
        return Ok(false);
    }
    let numbered = |n: usize| -> PathBuf {
        let mut s = path.as_os_str().to_owned();
        s.push(format!(".{n}"));
        PathBuf::from(s)
    };
    let _ = fs::remove_file(numbered(keep));
    for n in (1..keep).rev() {
        let from = numbered(n);
        if from.exists() {
            fs::rename(&from, numbered(n + 1))?;
        }
    }
    fs::rename(path, numbered(1))?;
    Ok(true)
}

fn rules() -> &'static [(Regex, &'static str)] {
    static RULES: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    RULES.get_or_init(|| {
        [
            (r"(?i)(authorization\s*[:=]\s*)[^\r\n]+", "${1}[REDACTED]"),
            (r"(?i)bearer\s+[A-Za-z0-9._~+/=-]+", "Bearer [REDACTED]"),
            (r"\b(?:github_pat_|gh[pousr]_)[A-Za-z0-9_]+", "[GITHUB_TOKEN]"),
            (r"(?i)XBL3\.0\s+x=[^\s;]*;[A-Za-z0-9._~+/=-]+", "XBL3.0 x=[REDACTED]"),
            (
                r#"(?i)("?(?:access_?token|refresh_?token|gsToken|token|userToken|device_?code|code|uhs|xuid|serverId|server_id|linkedXboxId)"?\s*[:=]\s*"?)[^"\s,}&]+"#,
                "${1}[REDACTED]",
            ),
            (r"eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+", "[JWT]"),
            (r"[A-Za-z0-9+/_-]{48,}={0,2}", "[TOKEN]"),
            (r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}", "[EMAIL]"),
            (r"\b2533\d{12}\b", "[XUID]"),
            (r"\bF[0-9A-F]{15}\b", "[CONSOLE]"),
            (r"(?i)\b(?:[0-9a-f]{1,4}:){4,7}[0-9a-f]{1,4}\b", "[IPv6]"),
            (r"/home/[^/\s]+", "/home/[USER]"),
            (r"/var/home/[^/\s]+", "/var/home/[USER]"),
            (r"/Users/[^/\s]+", "/Users/[USER]"),
            (r"(?i)\b[0-9a-f]{2}(?::[0-9a-f]{2}){5}\b", "[MAC]"),
        ]
        .into_iter()
        .map(|(re, rep)| (Regex::new(re).expect("valid redaction regex"), rep))
        .collect()
    })
}

/// Redacts secrets and personal identifiers from `text`.
pub fn sanitize(text: &str) -> String {
    let mut out = text.to_owned();
    for (re, rep) in rules() {
        out = re.replace_all(&out, *rep).into_owned();
    }
    redact_ipv4(&out)
}

/// Dotted quads become `[IP]`, except a value given for a field whose name ends in
/// "version" (`"layoutVersion":"1.2.3.4"`, `version=10.0.1.2`): those are version
/// numbers, not addresses.
fn redact_ipv4(text: &str) -> String {
    static IPV4: OnceLock<Regex> = OnceLock::new();
    let re = IPV4.get_or_init(|| {
        Regex::new(r#"(?i)(version"?\s*[:=]\s*"?)?\b(?:\d{1,3}\.){3}\d{1,3}\b"#)
            .expect("valid redaction regex")
    });
    re.replace_all(text, |caps: &regex::Captures<'_>| {
        if caps.get(1).is_some() {
            caps[0].to_owned()
        } else {
            "[IP]".to_owned()
        }
    })
    .into_owned()
}

/// The last `max_lines` lines of `path` (empty when unreadable).
pub fn tail(path: &Path, max_lines: usize) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

/// The last `max_lines` lines of the file that contain any of `needles`. Keeps the
/// stutter lines of a whole long stream, which the plain tail cuts off.
pub fn matching_tail(path: &Path, needles: &[&str], max_lines: usize) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| needles.iter().any(|needle| line.contains(needle)))
        .collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

/// A plain-text diagnostic report assembled from sections, sanitised as a whole.
#[derive(Debug, Default)]
pub struct Report {
    sections: Vec<(String, String)>,
}

impl Report {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn section(&mut self, title: impl Into<String>, body: impl Into<String>) -> &mut Self {
        self.sections.push((title.into(), body.into()));
        self
    }

    pub fn render(&self) -> String {
        let mut text = String::from("NexusOS diagnostic report (sanitised)\n");
        text.push_str(
            "Tokens, account identifiers, console ids, e-mail and IP addresses are redacted.\n\n",
        );
        for (title, body) in &self.sections {
            text.push_str(&format!("== {title} ==\n{body}\n\n"));
        }
        sanitize(&text)
    }

    /// Writes the report into `dir` as `nexusos-diagnostics-<stamp>.txt`.
    pub fn write_to(&self, dir: &Path, stamp: &str) -> io::Result<PathBuf> {
        fs::create_dir_all(dir)?;
        let path = dir.join(format!("nexusos-diagnostics-{stamp}.txt"));
        fs::write(&path, self.render())?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn matching_tail_keeps_only_the_matching_lines() {
        let dir = std::env::temp_dir().join(format!("nexus-matching-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("log");
        std::fs::write(
            &path,
            "a Stutter: one\nb other\nc Stutter: two\nd Video recovery: x\n",
        )
        .unwrap();
        assert_eq!(
            super::matching_tail(&path, &["Stutter:", "Video recovery"], 2),
            "c Stutter: two\nd Video recovery: x"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    use super::*;

    #[test]
    fn keeps_version_numbers_but_not_addresses() {
        let line = r#"[{"id":"x","layoutVersion":"1.2.3.4","tabVersion": "10.0.22.1"}] from 192.168.1.20, version=4.1.0.0"#;
        let out = sanitize(line);
        assert!(out.contains(r#""layoutVersion":"1.2.3.4""#), "{out}");
        assert!(out.contains(r#""tabVersion": "10.0.22.1""#), "{out}");
        assert!(out.contains("version=4.1.0.0"), "{out}");
        assert!(out.contains("from [IP],"), "{out}");
        assert!(!out.contains("192.168"), "{out}");
    }

    #[test]
    fn redacts_tokens_and_identifiers() {
        let raw = "Authorization: Bearer abc.def.ghi\n\
                   header XBL3.0 x=1234567890;eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.sig\n\
                   {\"gsToken\":\"secretvalue\",\"refresh_token\":\"M.R3_BAY.longvalue\"}\n\
                   user someone@example.com xuid 2533274812345678 console F4001234567890AB\n\
                   peer 192.168.1.20 path /home/alice/.local/share/nexusos\n\
                   opaque AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        let s = sanitize(raw);
        for secret in [
            "abc.def.ghi",
            "secretvalue",
            "longvalue",
            "someone@example.com",
            "2533274812345678",
            "F4001234567890AB",
            "192.168.1.20",
            "alice",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            "eyJhbGciOiJIUzI1NiJ9",
        ] {
            assert!(!s.contains(secret), "{secret} leaked in:\n{s}");
        }
        assert!(s.contains("/home/[USER]"));
    }

    #[test]
    fn leaves_ordinary_text() {
        let raw = "Stream connected 1920x1080 at 60 fps, decoder vaapi";
        assert_eq!(sanitize(raw), raw);
    }

    #[test]
    fn redacts_github_credentials_mac_addresses_and_macos_home() {
        let text = sanitize(
            "github_pat_exampleSecret ghp_oldSecret aa:bb:cc:dd:ee:ff /Users/alice/report",
        );
        assert!(!text.contains("exampleSecret") && !text.contains("oldSecret"));
        assert!(!text.contains("aa:bb") && !text.contains("alice"));
    }

    #[test]
    fn rotation_keeps_n_files() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("nexusos.log");
        for round in 0..5 {
            fs::write(&log, vec![b'x'; 100 + round]).unwrap();
            assert!(rotate(&log, 3, 50).unwrap());
        }
        assert!(!log.exists());
        assert!(dir.path().join("nexusos.log.1").exists());
        assert!(dir.path().join("nexusos.log.3").exists());
        assert!(!dir.path().join("nexusos.log.4").exists());
        // Newest rotation is .1.
        assert_eq!(
            fs::metadata(dir.path().join("nexusos.log.1"))
                .unwrap()
                .len(),
            104
        );
    }

    #[test]
    fn small_logs_are_not_rotated() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("a.log");
        fs::write(&log, b"tiny").unwrap();
        assert!(!rotate(&log, 3, 1024).unwrap());
        assert!(!rotate(&dir.path().join("missing"), 3, 1).unwrap());
    }

    #[test]
    fn report_is_sanitised() {
        let mut r = Report::new();
        r.section("Log", "Bearer zzz123");
        let text = r.render();
        assert!(text.contains("== Log =="));
        assert!(!text.contains("zzz123"));
        let dir = tempfile::tempdir().unwrap();
        let p = r.write_to(dir.path(), "x").unwrap();
        assert!(p.exists());
    }
}
