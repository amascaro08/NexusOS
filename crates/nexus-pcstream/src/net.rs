// NexusOS — GPL-3.0-only.
//! Bounded, cancellable host control. Numeric addresses only, fixed endpoints,
//! no redirects/proxies/cookies and no raw URL, certificate or response logging.
use crate::identity::Identity;
use openssl::{
    ssl::{HandshakeError, SslConnector, SslMethod, SslVerifyMode, SslVersion},
    x509::X509,
};
use std::{
    collections::HashSet,
    io::{BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("PC request cancelled")]
    Cancelled,
    #[error("PC request timed out")]
    Timeout,
    #[error("Cannot reach the PC service")]
    Network,
    #[error("PC TLS identity changed or did not match the paired certificate")]
    Identity,
    #[error("PC TLS negotiation failed")]
    Tls,
    #[error("PC service returned HTTP {0}")]
    Http(u16),
    #[error("PC service response is malformed")]
    Malformed,
    #[error("PC request or response exceeded its size limit")]
    Limit,
}
pub(crate) type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    ServerInfo,
    Pair,
    Apps,
    Launch,
    Resume,
}
impl Endpoint {
    fn path(self) -> &'static str {
        match self {
            Self::ServerInfo => "serverinfo",
            Self::Pair => "pair",
            Self::Apps => "applist",
            Self::Launch => "launch",
            Self::Resume => "resume",
        }
    }
}
struct Control<'a> {
    cancel: &'a AtomicBool,
    deadline: Instant,
}
impl Control<'_> {
    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            Err(Error::Cancelled)
        } else if Instant::now() >= self.deadline {
            Err(Error::Timeout)
        } else {
            Ok(())
        }
    }
}
enum Stream {
    Plain(TcpStream),
    Tls(openssl::ssl::SslStream<TcpStream>),
}
impl Read for Stream {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(bytes),
            Self::Tls(stream) => stream.read(bytes),
        }
    }
}
impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(bytes),
            Self::Tls(stream) => stream.write(bytes),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}
fn transient(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::Interrupted
    )
}
#[cfg(unix)]
fn wait_handshake(stream: &TcpStream, write: bool, control: &Control<'_>) -> Result<()> {
    use std::os::fd::AsRawFd;
    loop {
        control.check()?;
        let mut descriptor = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: if write { libc::POLLOUT } else { libc::POLLIN },
            revents: 0,
        };
        // SAFETY: descriptor points to one live pollfd, and the borrowed stream
        // keeps its socket open. Poll only waits; it performs no host mutation.
        let result = unsafe { libc::poll(&mut descriptor, 1, 100) };
        if result > 0 {
            return Ok(());
        }
        if result < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return Err(Error::Network);
        }
    }
}
#[cfg(not(unix))]
fn wait_handshake(_: &TcpStream, _: bool, _: &Control<'_>) -> Result<()> {
    Err(Error::Tls)
}
fn tls(
    stream: TcpStream,
    address: SocketAddr,
    identity: &Identity,
    pin: &X509,
    control: &Control<'_>,
) -> Result<Stream> {
    let pinned = Arc::new(pin.to_der().map_err(|_| Error::Identity)?);
    let pinned_check = Arc::clone(&pinned);
    let mismatch = Arc::new(AtomicBool::new(false));
    let mismatch_check = Arc::clone(&mismatch);
    let mut connector = SslConnector::builder(SslMethod::tls_client()).map_err(|_| Error::Tls)?;
    connector
        .set_min_proto_version(Some(SslVersion::TLS1_2))
        .map_err(|_| Error::Tls)?;
    connector
        .set_certificate(&identity.certificate)
        .map_err(|_| Error::Tls)?;
    connector
        .set_private_key(&identity.key)
        .map_err(|_| Error::Tls)?;
    connector.check_private_key().map_err(|_| Error::Tls)?;
    // GameStream uses self-signed identities, not DNS/CA identity. Exact leaf DER
    // pinning replaces CA/hostname checks; TLS still verifies private-key proof.
    connector.set_verify_callback(SslVerifyMode::PEER, move |_, context| {
        // The peer identity is the pinned leaf, independent of any optional
        // intermediates. An intermediate must never substitute for that leaf.
        if context.error_depth() != 0 {
            return true;
        }
        let matches = context
            .current_cert()
            .and_then(|cert| cert.to_der().ok())
            .is_some_and(|der| der.as_slice() == pinned_check.as_slice());
        if !matches {
            mismatch_check.store(true, Ordering::Release);
        }
        matches
    });
    let mut connection = connector.build().configure().map_err(|_| Error::Tls)?;
    connection.set_verify_hostname(false);
    connection.set_use_server_name_indication(false);
    stream.set_nonblocking(true).map_err(|_| Error::Network)?;
    let mut handshake = connection.connect(&address.ip().to_string(), stream);
    loop {
        control.check()?;
        match handshake {
            Ok(stream) => {
                // Check the actual negotiated peer too: a missing certificate
                // or a future handshake path skipping the callback cannot pass.
                if !stream
                    .ssl()
                    .peer_certificate()
                    .and_then(|cert| cert.to_der().ok())
                    .is_some_and(|der| der.as_slice() == pinned.as_slice())
                {
                    return Err(Error::Identity);
                }
                stream
                    .get_ref()
                    .set_nonblocking(false)
                    .map_err(|_| Error::Network)?;
                stream
                    .get_ref()
                    .set_read_timeout(Some(Duration::from_millis(200)))
                    .map_err(|_| Error::Network)?;
                stream
                    .get_ref()
                    .set_write_timeout(Some(Duration::from_millis(200)))
                    .map_err(|_| Error::Network)?;
                return Ok(Stream::Tls(stream));
            }
            Err(HandshakeError::WouldBlock(middle)) => {
                let writing = middle.error().code() == openssl::ssl::ErrorCode::WANT_WRITE;
                wait_handshake(middle.get_ref(), writing, control)?;
                handshake = middle.handshake();
            }
            Err(_) => {
                return Err(if mismatch.load(Ordering::Acquire) {
                    Error::Identity
                } else {
                    Error::Tls
                });
            }
        }
    }
}
fn read_some(reader: &mut impl Read, bytes: &mut [u8], control: &Control<'_>) -> Result<usize> {
    loop {
        control.check()?;
        match reader.read(bytes) {
            Ok(size) => return Ok(size),
            Err(error) if transient(&error) => {}
            Err(_) => return Err(Error::Network),
        }
    }
}
fn exact(reader: &mut impl Read, bytes: &mut [u8], control: &Control<'_>) -> Result<()> {
    let mut done = 0;
    while done < bytes.len() {
        let size = read_some(reader, &mut bytes[done..], control)?;
        if size == 0 {
            return Err(Error::Malformed);
        }
        done += size;
    }
    Ok(())
}
fn line(reader: &mut impl Read, maximum: usize, control: &Control<'_>) -> Result<Vec<u8>> {
    let mut line = Vec::new();
    let mut byte = [0];
    loop {
        if read_some(reader, &mut byte, control)? == 0 {
            return Err(Error::Malformed);
        }
        line.push(byte[0]);
        if line.len() > maximum {
            return Err(Error::Limit);
        }
        if byte[0] == b'\n' {
            return Ok(line);
        }
    }
}
fn response(reader: &mut impl Read, control: &Control<'_>) -> Result<Vec<u8>> {
    let status = line(reader, 1024, control)?;
    let status = std::str::from_utf8(&status).map_err(|_| Error::Malformed)?;
    let mut parts = status.split_ascii_whitespace();
    if !matches!(parts.next(), Some("HTTP/1.0" | "HTTP/1.1")) {
        return Err(Error::Malformed);
    }
    let status = parts
        .next()
        .ok_or(Error::Malformed)?
        .parse::<u16>()
        .map_err(|_| Error::Malformed)?;
    if status != 200 {
        return Err(Error::Http(status));
    }
    let mut header_size = 0;
    let mut content_length = None;
    let mut chunked = false;
    loop {
        let header = line(reader, 16384usize.saturating_sub(header_size), control)?;
        header_size += header.len();
        if header == b"\r\n" {
            break;
        }
        let header = std::str::from_utf8(&header).map_err(|_| Error::Malformed)?;
        let (key, value) = header.split_once(':').ok_or(Error::Malformed)?;
        let value = value.trim();
        if key.eq_ignore_ascii_case("Content-Length") {
            if content_length.is_some() {
                return Err(Error::Malformed);
            }
            let size = value.parse::<usize>().map_err(|_| Error::Malformed)?;
            if size > 1024 * 1024 {
                return Err(Error::Limit);
            }
            content_length = Some(size);
        } else if key.eq_ignore_ascii_case("Transfer-Encoding") {
            if chunked || !value.eq_ignore_ascii_case("chunked") {
                return Err(Error::Malformed);
            }
            chunked = true;
        }
    }
    if chunked && content_length.is_some() {
        return Err(Error::Malformed);
    }
    let mut body = Vec::new();
    if let Some(size) = content_length {
        body.resize(size, 0);
        exact(reader, &mut body, control)?;
    } else if chunked {
        loop {
            let header = line(reader, 64, control)?;
            let header = std::str::from_utf8(&header).map_err(|_| Error::Malformed)?;
            let size =
                usize::from_str_radix(header.trim().split(';').next().ok_or(Error::Malformed)?, 16)
                    .map_err(|_| Error::Malformed)?;
            if size > 1024 * 1024 - body.len() {
                return Err(Error::Limit);
            }
            if size == 0 {
                let mut trailers = 0;
                loop {
                    let tail = line(reader, 16384usize.saturating_sub(trailers), control)?;
                    trailers += tail.len();
                    if tail == b"\r\n" {
                        break;
                    }
                }
                break;
            }
            let before = body.len();
            body.resize(before + size, 0);
            exact(reader, &mut body[before..], control)?;
            let mut end = [0; 2];
            exact(reader, &mut end, control)?;
            if end != *b"\r\n" {
                return Err(Error::Malformed);
            }
        }
    } else {
        let mut chunk = [0; 4096];
        loop {
            let size = read_some(reader, &mut chunk, control)?;
            if size == 0 {
                break;
            }
            if size > 1024 * 1024 - body.len() {
                return Err(Error::Limit);
            }
            body.extend_from_slice(&chunk[..size]);
        }
    }
    Ok(body)
}
pub fn request(
    address: SocketAddr,
    identity: Option<&Identity>,
    pin: Option<&X509>,
    endpoint: Endpoint,
    parameters: &[(&str, String)],
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<Vec<u8>> {
    if address.ip().is_unspecified()
        || address.ip().is_multicast()
        || address.port() == 0
        || timeout.is_zero()
        || timeout > Duration::from_secs(120)
    {
        return Err(Error::Malformed);
    }
    let control = Control {
        cancel,
        deadline: Instant::now() + timeout,
    };
    control.check()?;
    if identity.is_some() != pin.is_some()
        || (matches!(
            endpoint,
            Endpoint::Apps | Endpoint::Launch | Endpoint::Resume
        ) && pin.is_none())
    {
        return Err(Error::Identity);
    }
    if parameters.len() > 32 {
        return Err(Error::Limit);
    }
    let mut keys = HashSet::new();
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in parameters {
        if key.is_empty()
            || key.len() > 64
            || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || !keys.insert(*key)
            || value.len() > 16384
        {
            return Err(Error::Malformed);
        }
        query.append_pair(key, value);
    }
    let query = query.finish();
    if query.len() > 32768 {
        return Err(Error::Limit);
    }
    control.check()?;
    let stream = TcpStream::connect_timeout(
        &address,
        (control.deadline.saturating_duration_since(Instant::now())).min(Duration::from_secs(2)),
    )
    .map_err(|error| {
        if transient(&error) {
            Error::Timeout
        } else {
            Error::Network
        }
    })?;
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .map_err(|_| Error::Network)?;
    stream
        .set_write_timeout(Some(Duration::from_millis(200)))
        .map_err(|_| Error::Network)?;
    let mut stream = match (identity, pin) {
        (Some(identity), Some(pin)) => tls(stream, address, identity, pin, &control)?,
        (None, None) => Stream::Plain(stream),
        _ => return Err(Error::Identity),
    };
    let message = format!(
        "GET /{}?{} HTTP/1.0\r\nHost: {}\r\nConnection: close\r\nAccept: application/xml\r\n\r\n",
        endpoint.path(),
        query,
        address
    );
    let mut sent = 0;
    while sent < message.len() {
        control.check()?;
        match stream.write(&message.as_bytes()[sent..]) {
            Ok(0) => return Err(Error::Network),
            Ok(size) => sent += size,
            Err(error) if transient(&error) => {}
            Err(_) => return Err(Error::Network),
        }
    }
    response(&mut BufReader::new(stream), &control)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn parse(bytes: &[u8]) -> Result<Vec<u8>> {
        response(
            &mut std::io::Cursor::new(bytes),
            &Control {
                cancel: &AtomicBool::new(false),
                deadline: Instant::now() + Duration::from_secs(1),
            },
        )
    }
    #[test]
    fn bounded_content_length_chunked_and_close_delimited_replies_are_supported() {
        assert_eq!(
            parse(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ntest").unwrap(),
            b"test"
        );
        assert_eq!(parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nte\r\n2\r\nst\r\n0\r\n\r\n").unwrap(),b"test");
        assert_eq!(parse(b"HTTP/1.0 200 OK\r\n\r\ntest").unwrap(), b"test");
    }
    #[test]
    fn redirects_ambiguous_lengths_and_oversize_responses_do_not_forward_credentials() {
        assert_eq!(
            parse(b"HTTP/1.1 302 Found\r\nLocation: https://elsewhere/secret\r\n\r\n"),
            Err(Error::Http(302))
        );
        assert_eq!(
            parse(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nContent-Length: 4\r\n\r\ntest"),
            Err(Error::Malformed)
        );
        assert_eq!(
            parse(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n"),
            Err(Error::Malformed)
        );
        assert_eq!(
            parse(b"HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\n\r\n"),
            Err(Error::Limit)
        );
        assert_eq!(
            parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n100001\r\n"),
            Err(Error::Limit)
        );
    }
    #[test]
    fn authenticated_endpoints_cannot_fall_back_to_plain_http() {
        let cancel = AtomicBool::new(false);
        for endpoint in [Endpoint::Apps, Endpoint::Launch, Endpoint::Resume] {
            assert_eq!(
                request(
                    "127.0.0.1:9".parse().unwrap(),
                    None,
                    None,
                    endpoint,
                    &[("rikey", "sensitive".into())],
                    &cancel,
                    Duration::from_secs(1)
                ),
                Err(Error::Identity)
            );
        }
    }
    #[test]
    fn pinned_tls_accepts_only_the_actual_server_and_presents_the_client_certificate() {
        use openssl::ssl::SslAcceptor;
        use std::net::TcpListener;
        for correct_pin in [true, false] {
            let client = Identity::generate().unwrap();
            let server = Identity::generate().unwrap();
            let actual = server.certificate.clone();
            let pin = if correct_pin {
                actual
            } else {
                Identity::generate().unwrap().certificate
            };
            let expected_client = client.certificate.to_der().unwrap();
            let mut acceptor =
                SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server()).unwrap();
            acceptor.set_certificate(&server.certificate).unwrap();
            acceptor.set_private_key(&server.key).unwrap();
            acceptor.set_verify_callback(
                SslVerifyMode::PEER | SslVerifyMode::FAIL_IF_NO_PEER_CERT,
                move |_, ctx| {
                    ctx.error_depth() == 0
                        && ctx
                            .current_cert()
                            .and_then(|cert| cert.to_der().ok())
                            .is_some_and(|der| der == expected_client)
                },
            );
            let acceptor = acceptor.build();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let worker = std::thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                if let Ok(mut stream) = acceptor.accept(stream) {
                    let mut request = Vec::new();
                    let mut byte = [0];
                    while request.len() < 32768 && !request.ends_with(b"\r\n\r\n") {
                        match stream.read(&mut byte) {
                            Ok(1) => request.push(byte[0]),
                            _ => return false,
                        }
                    }
                    if !request.starts_with(b"GET /applist?") {
                        return false;
                    }
                    stream
                        .write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nok")
                        .unwrap();
                    true
                } else {
                    false
                }
            });
            let response = request(
                address,
                Some(&client),
                Some(&pin),
                Endpoint::Apps,
                &[],
                &AtomicBool::new(false),
                Duration::from_secs(5),
            );
            if correct_pin {
                assert_eq!(response.unwrap(), b"ok");
                assert!(worker.join().unwrap());
            } else {
                assert_eq!(response, Err(Error::Identity));
                assert!(!worker.join().unwrap());
            }
        }
    }
    #[test]
    fn cancellation_interrupts_a_stalled_tls_handshake() {
        use std::{net::TcpListener, sync::mpsc};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (accepted_tx, accepted_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            accepted_tx.send(()).unwrap();
            // Hold the socket open without answering ClientHello. Channels
            // coordinate the test; there is no sleep or remote host dependency.
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        });
        let client = Identity::generate().unwrap();
        let pin = Identity::generate().unwrap().certificate;
        let worker = std::thread::spawn(move || {
            request(
                address,
                Some(&client),
                Some(&pin),
                Endpoint::Apps,
                &[],
                &worker_cancel,
                Duration::from_secs(5),
            )
        });
        accepted_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        cancel.store(true, Ordering::Release);
        let result = worker.join().unwrap();
        release_tx.send(()).unwrap();
        server.join().unwrap();
        assert_eq!(result, Err(Error::Cancelled));
    }
    #[test]
    fn pre_cancelled_requests_and_timeouts_stop_without_unbounded_io() {
        let cancel = AtomicBool::new(true);
        assert_eq!(
            request(
                "127.0.0.1:9".parse().unwrap(),
                None,
                None,
                Endpoint::Pair,
                &[],
                &cancel,
                Duration::from_secs(1)
            ),
            Err(Error::Cancelled)
        );
        let control = Control {
            cancel: &AtomicBool::new(false),
            deadline: Instant::now(),
        };
        assert_eq!(
            response(&mut std::io::Cursor::new(b"anything"), &control),
            Err(Error::Timeout)
        );
    }
}
