//! Minimal client for Handheld Daemon's local HTTP API (`127.0.0.1:5335/api/v1`).
//!
//! hhd writes a bearer token to `/tmp/hhd/token` (mode 0644) for the session user when
//! its API is enabled. NexusOS only reads and writes *settings* through this API (the
//! same thing hhd's own UI and `hhdctl` do); it never talks to the controller itself.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::Value;

pub const DEFAULT_ADDR: &str = "127.0.0.1:5335";
pub const DEFAULT_TOKEN_FILE: &str = "/tmp/hhd/token";

#[derive(Debug, Clone)]
pub struct HhdClient {
    addr: SocketAddr,
    token: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum HhdError {
    #[error("hhd not reachable: {0}")]
    Io(#[from] std::io::Error),
    #[error("hhd returned HTTP {0}")]
    Status(u16),
    #[error("hhd response malformed")]
    Malformed,
}

impl HhdClient {
    /// Connects to the default address with the token from `HHD_TOKEN_FILE` or
    /// `/tmp/hhd/token`. Returns `None` when no hhd API answers.
    pub fn discover() -> Option<Self> {
        let token_file =
            std::env::var("HHD_TOKEN_FILE").unwrap_or_else(|_| DEFAULT_TOKEN_FILE.to_owned());
        let token = std::fs::read_to_string(token_file)
            .ok()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty());
        let client = Self {
            addr: DEFAULT_ADDR.parse().ok()?,
            token,
        };
        client.get_state().ok().map(|_| client)
    }

    pub fn with(addr: SocketAddr, token: Option<String>) -> Self {
        Self { addr, token }
    }

    fn request(&self, method: &str, path: &str, body: Option<&str>) -> Result<Value, HhdError> {
        let mut stream = TcpStream::connect_timeout(&self.addr, Duration::from_millis(500))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;
        let body = body.unwrap_or("");
        let auth = self
            .token
            .as_ref()
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )?;
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw)?;
        parse_response(&raw)
    }

    /// The full settings state (`GET /api/v1/state`).
    pub fn get_state(&self) -> Result<Value, HhdError> {
        self.request("GET", "/api/v1/state", None)
    }

    /// Updates settings given as flat dotted keys (`{"rgb.handheld.mode.mode": "solid"}`).
    pub fn set_state(&self, flat: &Value) -> Result<Value, HhdError> {
        self.request("POST", "/api/v1/state", Some(&flat.to_string()))
    }
}

/// Splits an HTTP/1.1 response and parses its JSON body (chunked encoding included).
pub fn parse_response(raw: &[u8]) -> Result<Value, HhdError> {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text.split_once("\r\n\r\n").ok_or(HhdError::Malformed)?;
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or(HhdError::Malformed)?;
    if !(200..300).contains(&status) {
        return Err(HhdError::Status(status));
    }
    let body = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        dechunk(body)
    } else {
        body.to_owned()
    };
    if body.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&body).map_err(|_| HhdError::Malformed)
}

fn dechunk(mut body: &str) -> String {
    let mut out = String::new();
    while let Some((size, rest)) = body.split_once("\r\n") {
        let Ok(n) = usize::from_str_radix(size.trim(), 16) else {
            break;
        };
        if n == 0 || rest.len() < n {
            break;
        }
        out.push_str(&rest[..n]);
        body = rest[n..].trim_start_matches("\r\n");
    }
    out
}

/// Looks up a dotted key in hhd's nested state.
pub fn lookup<'a>(state: &'a Value, dotted: &str) -> Option<&'a Value> {
    dotted.split('.').try_fold(state, |v, k| v.get(k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn parses_plain_and_chunked() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"a\":1}";
        assert_eq!(parse_response(raw).unwrap()["a"], 1);
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:2}\r\n0\r\n\r\n";
        assert_eq!(parse_response(raw).unwrap()["a"], 2);
        assert!(matches!(
            parse_response(b"HTTP/1.1 401 Unauthorized\r\n\r\n"),
            Err(HhdError::Status(401))
        ));
    }

    #[test]
    fn lookup_dotted() {
        let v: Value =
            serde_json::from_str(r#"{"rgb":{"handheld":{"mode":{"mode":"solid"}}}}"#).unwrap();
        assert_eq!(lookup(&v, "rgb.handheld.mode.mode").unwrap(), "solid");
        assert!(lookup(&v, "rgb.missing").is_none());
    }

    #[test]
    fn round_trip_against_local_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            // Read the whole request (headers + Content-Length body) before answering.
            let mut raw = Vec::new();
            let mut buf = [0u8; 1024];
            loop {
                let n = s.read(&mut buf).unwrap();
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let len = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if body.len() >= len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let req = String::from_utf8_lossy(&raw).into_owned();
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"ok\":true}")
                .unwrap();
            req
        });
        let client = HhdClient::with(addr, Some("TOKEN".into()));
        let v = client
            .set_state(&serde_json::json!({"rgb.handheld.mode.mode": "solid"}))
            .unwrap();
        assert_eq!(v["ok"], true);
        let req = server.join().unwrap();
        assert!(req.starts_with("POST /api/v1/state"));
        assert!(req.contains("Authorization: Bearer TOKEN"));
        assert!(req.contains("rgb.handheld.mode.mode"));
    }
}
