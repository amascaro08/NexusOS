// NexusOS — GPL-3.0-only.
//! Typed generation-7 host control. HTTP is confined to pre-pair inspection and
//! the PIN challenge transcript; app listing/launch/resume require a pinned peer.
//! Pairing returns verified host data but never persists it implicitly.
use crate::{
    identity::{self, Identity, Pairing},
    net::{self, Endpoint},
    store::{Host, Preferences},
    xml::{self, Document},
};
use openssl::x509::X509;
use std::{
    collections::HashSet,
    net::{IpAddr, SocketAddr},
    sync::atomic::AtomicBool,
    time::Duration,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Network(#[from] net::Error),
    #[error(transparent)]
    Pairing(#[from] identity::Error),
    #[error("PC service returned status {0}")]
    Status(u16),
    #[error("PC service response is malformed or unsupported")]
    Invalid,
    #[error("PC no longer recognises this client; pair again")]
    NotPaired,
    #[error("A different PC app is active; close it on the host before launching this app")]
    Busy,
    #[error("The PC identity changed; the saved pairing was preserved")]
    HostChanged,
    #[error("The selected app is no longer in the host's app list")]
    AppUnavailable,
}
impl From<xml::Error> for Error {
    fn from(_: xml::Error) -> Self {
        Self::Invalid
    }
}
type Result<T> = std::result::Result<T, Error>;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

// No Debug: even successful host responses may contain private machine details.
pub struct ServerInfo {
    pub name: String,
    pub server_id: String,
    pub app_version: String,
    pub https_port: u16,
    pub codec_modes: u32,
    pub paired: Option<bool>,
    pub active_app: Option<u32>,
}
#[derive(Clone)]
pub struct App {
    pub id: u32,
    pub title: String,
}
fn field<'a>(document: &'a Document, name: &str) -> Result<&'a str> {
    document
        .field(name)?
        .filter(|value| !value.is_empty())
        .ok_or(Error::Invalid)
}
fn text(value: &str, maximum: usize) -> Result<String> {
    if value.is_empty() || value.len() > maximum || value.chars().any(char::is_control) {
        Err(Error::Invalid)
    } else {
        Ok(value.to_owned())
    }
}
fn positive(value: &str) -> Result<u32> {
    value
        .parse::<u32>()
        .ok()
        .filter(|id| *id > 0 && *id <= i32::MAX as u32)
        .ok_or(Error::Invalid)
}
fn version(value: &str) -> Result<String> {
    let parts: Vec<_> = value.split('.').collect();
    if parts.len() != 4
        || parts.iter().any(|part| part.parse::<i32>().is_err())
        || parts[0].parse::<u32>().unwrap_or(0) < 7
    {
        return Err(Error::Invalid);
    }
    text(value, 64)
}
fn document(bytes: &[u8]) -> Result<Document> {
    let document = xml::parse(bytes)?;
    if document.status != 200 {
        return Err(Error::Status(document.status));
    }
    Ok(document)
}
fn info(document: &Document) -> Result<ServerInfo> {
    let state = field(document, "state")?;
    let active_app = if state.ends_with("_SERVER_BUSY") {
        Some(positive(field(document, "currentgame")?)?)
    } else if state.ends_with("_SERVER_FREE") {
        None
    } else {
        return Err(Error::Invalid);
    };
    let paired = match document.field("PairStatus")? {
        None => None,
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => return Err(Error::Invalid),
    };
    let https_port = field(document, "HttpsPort")?
        .parse()
        .map_err(|_| Error::Invalid)?;
    let codec_modes = field(document, "ServerCodecModeSupport")?
        .parse::<u32>()
        .map_err(|_| Error::Invalid)?;
    if https_port == 0 || codec_modes & 1 == 0 {
        return Err(Error::Invalid);
    }
    Ok(ServerInfo {
        name: text(field(document, "hostname")?, 160)?,
        server_id: text(field(document, "uniqueid")?, 128)?,
        app_version: version(field(document, "appversion")?)?,
        https_port,
        codec_modes,
        paired,
        active_app,
    })
}
fn apps(document: &Document) -> Result<Vec<App>> {
    let mut ids = HashSet::new();
    let mut apps = Vec::new();
    for node in document.apps()? {
        let id = positive(node.field("ID")?.ok_or(Error::Invalid)?)?;
        if !ids.insert(id) {
            return Err(Error::Invalid);
        }
        apps.push(App {
            id,
            title: text(node.field("AppTitle")?.ok_or(Error::Invalid)?, 512)?,
        });
    }
    Ok(apps)
}
// Injectable only within this crate; no caller-selected paths or unpinned transport.
trait Wire {
    fn get(
        &self,
        address: SocketAddr,
        trust: Option<(&Identity, &X509)>,
        endpoint: Endpoint,
        parameters: &[(&str, String)],
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> net::Result<Vec<u8>>;
}
struct Http;
impl Wire for Http {
    fn get(
        &self,
        address: SocketAddr,
        trust: Option<(&Identity, &X509)>,
        endpoint: Endpoint,
        parameters: &[(&str, String)],
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> net::Result<Vec<u8>> {
        net::request(
            address,
            trust.map(|(identity, _)| identity),
            trust.map(|(_, pin)| pin),
            endpoint,
            parameters,
            cancel,
            timeout,
        )
    }
}
pub struct Client<'a> {
    identity: &'a Identity,
    cancel: &'a AtomicBool,
    wire: Http,
}
impl<'a> Client<'a> {
    pub fn new(identity: &'a Identity, cancel: &'a AtomicBool) -> Self {
        Self {
            identity,
            cancel,
            wire: Http,
        }
    }
    /// Unauthenticated discovery data is used only to display the chosen host and
    /// begin PIN pairing, never to replace a saved pin or launch an application.
    pub fn inspect(&self, address: SocketAddr) -> Result<ServerInfo> {
        inspect(&self.wire, self.identity, self.cancel, address)
    }
    /// The UI must display this one-time PIN while this worker waits for the host.
    /// Cancellation does not send a broad remote unpair/quit command.
    pub fn pair(&self, address: SocketAddr, pin: &str) -> Result<Host> {
        pair(&self.wire, self.identity, self.cancel, address, pin)
    }
    pub fn apps(&self, host: &Host) -> Result<Vec<App>> {
        let paired = Paired::new(&self.wire, self.identity, self.cancel, host)?;
        paired.info()?;
        apps(&paired.get(Endpoint::Apps, &[], REQUEST_TIMEOUT)?)
    }
    pub fn launch(&self, host: &Host, app_id: u32, preferences: Preferences) -> Result<Launch> {
        launch(
            &self.wire,
            self.identity,
            self.cancel,
            host,
            app_id,
            preferences,
        )
    }
}
fn get(
    wire: &impl Wire,
    context: (&Identity, &AtomicBool),
    address: SocketAddr,
    trust: Option<&X509>,
    endpoint: Endpoint,
    parameters: &[(&str, String)],
    timeout: Duration,
) -> Result<Document> {
    let (identity, cancel) = context;
    let mut query = vec![
        ("uniqueid", identity.client_id().to_owned()),
        ("uuid", uuid::Uuid::new_v4().simple().to_string()),
    ];
    query.extend_from_slice(parameters);
    document(&wire.get(
        address,
        trust.map(|pin| (identity, pin)),
        endpoint,
        &query,
        cancel,
        timeout,
    )?)
}
fn inspect(
    wire: &impl Wire,
    identity: &Identity,
    cancel: &AtomicBool,
    address: SocketAddr,
) -> Result<ServerInfo> {
    info(&get(
        wire,
        (identity, cancel),
        address,
        None,
        Endpoint::ServerInfo,
        &[],
        REQUEST_TIMEOUT,
    )?)
}
fn pair(
    wire: &impl Wire,
    identity: &Identity,
    cancel: &AtomicBool,
    address: SocketAddr,
    pin: &str,
) -> Result<Host> {
    if pin.len() != 4 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Invalid);
    }
    let initial = inspect(wire, identity, cancel, address)?;
    let salt = identity::random::<16>()?;
    let pair_request =
        |trust: Option<&X509>, parameters: &[(&str, String)], timeout| -> Result<Document> {
            let mut query = vec![
                ("devicename", "NexusOS".into()),
                ("updateState", "1".into()),
            ];
            query.extend_from_slice(parameters);
            let port = if trust.is_some() {
                initial.https_port
            } else {
                address.port()
            };
            let document = get(
                wire,
                (identity, cancel),
                SocketAddr::new(address.ip(), port),
                trust,
                Endpoint::Pair,
                &query,
                timeout,
            )?;
            if document.field("paired")? != Some("1") {
                return Err(Error::NotPaired);
            }
            Ok(document)
        };
    let certificate = pair_request(
        None,
        &[
            ("phrase", "getservercert".into()),
            ("salt", identity::hex(&salt)),
            ("clientcert", identity::hex(&identity.certificate_pem()?)),
        ],
        Duration::from_secs(90),
    )?;
    let server_pem = identity::unhex(field(&certificate, "plaincert")?, 16384)?;
    let temporary_pin = X509::from_pem(&server_pem).map_err(|_| Error::Invalid)?;
    let mut transcript = Pairing::new(pin, salt, &server_pem)?;
    let challenge = pair_request(
        None,
        &[(
            "clientchallenge",
            identity::hex(&transcript.encrypted_challenge()?),
        )],
        REQUEST_TIMEOUT,
    )?;
    let answer = transcript.answer(
        identity,
        &identity::unhex(field(&challenge, "challengeresponse")?, 48)?,
    )?;
    let secret = pair_request(
        None,
        &[("serverchallengeresp", identity::hex(&answer))],
        REQUEST_TIMEOUT,
    )?;
    // Only a successful PIN-derived challenge plus signature proof authorises
    // sending the client secret and proceeding to the mutually authenticated TLS.
    let proof = transcript.finish(
        identity,
        &identity::unhex(field(&secret, "pairingsecret")?, 16384)?,
    )?;
    pair_request(
        None,
        &[("clientpairingsecret", identity::hex(&proof))],
        REQUEST_TIMEOUT,
    )?;
    pair_request(
        Some(&temporary_pin),
        &[("phrase", "pairchallenge".into())],
        REQUEST_TIMEOUT,
    )?;
    let mut host = Host {
        id: uuid::Uuid::new_v4().simple().to_string(),
        name: initial.name,
        address: address.ip(),
        http_port: address.port(),
        https_port: initial.https_port,
        server_id: Some(initial.server_id),
        certificate_pem: String::from_utf8(server_pem).map_err(|_| Error::Invalid)?,
        preferences: Preferences::default(),
    };
    let verified = Paired::new(wire, identity, cancel, &host)?.info()?;
    host.name = verified.name;
    if !host.valid() {
        return Err(Error::Invalid);
    }
    Ok(host)
}
struct Paired<'a, W> {
    wire: &'a W,
    identity: &'a Identity,
    cancel: &'a AtomicBool,
    host: &'a Host,
    pin: X509,
}
impl<'a, W: Wire> Paired<'a, W> {
    fn new(
        wire: &'a W,
        identity: &'a Identity,
        cancel: &'a AtomicBool,
        host: &'a Host,
    ) -> Result<Self> {
        if !host.valid() {
            return Err(Error::Invalid);
        }
        Ok(Self {
            wire,
            identity,
            cancel,
            host,
            pin: X509::from_pem(host.certificate_pem.as_bytes()).map_err(|_| Error::Invalid)?,
        })
    }
    fn get(
        &self,
        endpoint: Endpoint,
        parameters: &[(&str, String)],
        timeout: Duration,
    ) -> Result<Document> {
        get(
            self.wire,
            (self.identity, self.cancel),
            SocketAddr::new(self.host.address, self.host.https_port),
            Some(&self.pin),
            endpoint,
            parameters,
            timeout,
        )
    }
    fn info(&self) -> Result<ServerInfo> {
        let info = info(&self.get(Endpoint::ServerInfo, &[], REQUEST_TIMEOUT)?)?;
        if self
            .host
            .server_id
            .as_ref()
            .is_some_and(|id| id != &info.server_id)
        {
            return Err(Error::HostChanged);
        }
        if info.paired != Some(true) {
            return Err(Error::NotPaired);
        }
        Ok(info)
    }
}
/// Launch material contains input encryption keys and a private RTSP URL, so it
/// deliberately has no Debug/Serialize implementation and never enters reports.
pub struct Launch {
    pub address: IpAddr,
    pub app_version: String,
    pub rtsp_url: String,
    pub codec_modes: u32,
    pub preferences: Preferences,
    pub input_key: [u8; 16],
    pub input_iv: [u8; 16],
}
impl Launch {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn into_native(self) -> crate::native::StartConfig {
        crate::native::StartConfig {
            address: self.address,
            app_version: self.app_version,
            rtsp_url: self.rtsp_url,
            codec_modes: self.codec_modes,
            width: self.preferences.width(),
            height: self.preferences.height,
            fps: self.preferences.fps,
            bitrate_kbps: self.preferences.bitrate_kbps,
            input_key: self.input_key,
            input_iv: self.input_iv,
        }
    }
}
fn launch(
    wire: &impl Wire,
    identity: &Identity,
    cancel: &AtomicBool,
    host: &Host,
    app_id: u32,
    preferences: Preferences,
) -> Result<Launch> {
    if !preferences.valid() || app_id == 0 || app_id > i32::MAX as u32 {
        return Err(Error::Invalid);
    }
    let paired = Paired::new(wire, identity, cancel, host)?;
    let info = paired.info()?;
    // Never implicitly terminate an existing host app, even if a stale UI list
    // still offers another app. Re-read authenticated state immediately before launch.
    if info.active_app.is_some_and(|id| id != app_id) {
        return Err(Error::Busy);
    }
    if !apps(&paired.get(Endpoint::Apps, &[], REQUEST_TIMEOUT)?)?
        .iter()
        .any(|app| app.id == app_id)
    {
        return Err(Error::AppUnavailable);
    }
    let (input_key, input_iv) = identity::input_credentials()?;
    let parameters = [
        ("appid", app_id.to_string()),
        (
            "mode",
            format!(
                "{}x{}x{}",
                preferences.width(),
                preferences.height,
                preferences.fps
            ),
        ),
        ("additionalStates", "1".into()),
        ("sops", "0".into()),
        ("rikey", identity::hex(&input_key)),
        (
            "rikeyid",
            i32::from_be_bytes(input_iv[..4].try_into().map_err(|_| Error::Invalid)?).to_string(),
        ),
        ("localAudioPlayMode", "0".into()),
        ("surroundAudioInfo", "196610".into()),
        ("remoteControllersBitmap", "1".into()),
        ("gcmap", "1".into()),
        ("gcpersist", "0".into()),
        // Pinned moonlight-common-c LiGetLaunchUrlQueryParameters() currently
        // returns &corever=1. Keep this explicit, rather than interpreting a URL.
        ("corever", "1".into()),
    ];
    let endpoint = if info.active_app.is_some() {
        Endpoint::Resume
    } else {
        Endpoint::Launch
    };
    let result = paired.get(endpoint, &parameters, Duration::from_secs(60))?;
    let url = field(&result, "sessionUrl0")?;
    if url.len() > 1024 || url.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    let parsed = url::Url::parse(url).map_err(|_| Error::Invalid)?;
    if !["rtsp", "rtspenc"].contains(&parsed.scheme())
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
    {
        return Err(Error::Invalid);
    }
    Ok(Launch {
        address: host.address,
        app_version: info.app_version,
        rtsp_url: url.into(),
        codec_modes: info.codec_modes,
        preferences,
        input_key,
        input_iv,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    fn reply(fields: &str) -> Vec<u8> {
        format!(r#"<root status_code="200">{fields}</root>"#).into_bytes()
    }
    fn server_fields(active: Option<u32>, paired: bool) -> String {
        format!(
            "<hostname>Test PC</hostname><uniqueid>server-identity</uniqueid><appversion>7.1.431.-1</appversion><HttpsPort>47984</HttpsPort><ServerCodecModeSupport>1</ServerCodecModeSupport><PairStatus>{}</PairStatus><state>SUNSHINE_SERVER_{}</state><currentgame>{}</currentgame>",
            u8::from(paired),
            if active.is_some() { "BUSY" } else { "FREE" },
            active.unwrap_or(99)
        )
    }
    fn host() -> Host {
        Host {
            id: "a".repeat(32),
            name: "Test PC".into(),
            address: "127.0.0.1".parse().unwrap(),
            http_port: 47989,
            https_port: 47984,
            server_id: Some("server-identity".into()),
            certificate_pem: String::from_utf8(
                Identity::generate().unwrap().certificate_pem().unwrap(),
            )
            .unwrap(),
            preferences: Preferences::default(),
        }
    }
    type Step = (Endpoint, bool, Vec<u8>);
    struct Script {
        steps: RefCell<std::collections::VecDeque<Step>>,
        queries: RefCell<Vec<Vec<(String, String)>>>,
    }
    impl Script {
        fn new(steps: Vec<Step>) -> Self {
            Self {
                steps: RefCell::new(steps.into()),
                queries: RefCell::new(Vec::new()),
            }
        }
    }
    impl Wire for Script {
        fn get(
            &self,
            address: SocketAddr,
            trust: Option<(&Identity, &X509)>,
            endpoint: Endpoint,
            parameters: &[(&str, String)],
            cancel: &AtomicBool,
            _timeout: Duration,
        ) -> net::Result<Vec<u8>> {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(net::Error::Cancelled);
            }
            let (expected, pinned, reply) = self
                .steps
                .borrow_mut()
                .pop_front()
                .expect("unexpected host request");
            assert_eq!(endpoint, expected);
            assert_eq!(trust.is_some(), pinned);
            assert_eq!(address.port(), if pinned { 47984 } else { 47989 });
            assert!(parameters.iter().any(|(key, _)| *key == "uniqueid"));
            assert!(
                parameters
                    .iter()
                    .any(|(key, value)| *key == "uuid" && uuid::Uuid::parse_str(value).is_ok())
            );
            self.queries.borrow_mut().push(
                parameters
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect(),
            );
            Ok(reply)
        }
    }
    #[test]
    fn stale_currentgame_is_ignored_only_when_explicitly_free_and_ambiguous_fields_fail() {
        assert_eq!(
            info(&document(&reply(&server_fields(None, true))).unwrap())
                .unwrap()
                .active_app,
            None
        );
        assert_eq!(
            info(&document(&reply(&server_fields(Some(1), true))).unwrap())
                .unwrap()
                .active_app,
            Some(1)
        );
        for bad in [
            server_fields(None, true).replace("<HttpsPort>47984</HttpsPort>", ""),
            server_fields(None, true).replace("SUNSHINE_SERVER_FREE", "UNKNOWN"),
            server_fields(None, true).replace("7.1.431.-1", "6.1.431.0"),
            server_fields(None, true) + "<PairStatus>0</PairStatus>",
        ] {
            assert!(info(&document(&reply(&bad)).unwrap()).is_err());
        }
        assert!(apps(&document(&reply("<App><ID>1</ID><AppTitle>A</AppTitle></App><App><ID>1</ID><AppTitle>B</AppTitle></App>")).unwrap()).is_err());
    }
    #[test]
    fn launch_and_resume_revalidate_apps_use_tls_and_never_persist_controllers() {
        let identity = Identity::generate().unwrap();
        let host = host();
        let cancel = AtomicBool::new(false);
        for active in [None, Some(1)] {
            let wire = Script::new(vec![
                (
                    Endpoint::ServerInfo,
                    true,
                    reply(&server_fields(active, true)),
                ),
                (
                    Endpoint::Apps,
                    true,
                    reply("<App><ID>1</ID><AppTitle>Desktop</AppTitle></App>"),
                ),
                (
                    if active.is_some() {
                        Endpoint::Resume
                    } else {
                        Endpoint::Launch
                    },
                    true,
                    reply("<sessionUrl0>rtspenc://127.0.0.1:48010</sessionUrl0>"),
                ),
            ]);
            let result =
                launch(&wire, &identity, &cancel, &host, 1, Preferences::default()).unwrap();
            assert!(wire.steps.borrow().is_empty());
            let queries = wire.queries.borrow();
            let query = queries.last().unwrap();
            let value = |key: &str| query.iter().find(|(k, _)| k == key).unwrap().1.as_str();
            assert_eq!(value("gcpersist"), "0");
            assert_eq!(value("gcmap"), "1");
            assert_eq!(value("surroundAudioInfo"), "196610");
            assert_eq!(
                identity::unhex(value("rikey"), 16).unwrap(),
                result.input_key
            );
            assert_eq!(
                value("rikeyid").parse::<i32>().unwrap().to_be_bytes(),
                result.input_iv[..4]
            );
            assert_eq!(result.input_iv[4..], [0; 12]);
            assert_eq!(value("mode"), "1920x1080x60");
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            assert_eq!(crate::native::launch_parameters(), "&corever=1");
        }
    }
    #[test]
    fn another_active_app_missing_app_and_changed_identity_never_launch_or_quit() {
        let identity = Identity::generate().unwrap();
        let host = host();
        let cancel = AtomicBool::new(false);
        let wire = Script::new(vec![(
            Endpoint::ServerInfo,
            true,
            reply(&server_fields(Some(2), true)),
        )]);
        assert!(matches!(
            launch(&wire, &identity, &cancel, &host, 1, Preferences::default()),
            Err(Error::Busy)
        ));
        let wire = Script::new(vec![
            (
                Endpoint::ServerInfo,
                true,
                reply(&server_fields(None, true)),
            ),
            (Endpoint::Apps, true, reply("")),
        ]);
        assert!(matches!(
            launch(&wire, &identity, &cancel, &host, 1, Preferences::default()),
            Err(Error::AppUnavailable)
        ));
        for (fields, changed) in [
            (
                server_fields(None, true).replace("server-identity", "other"),
                true,
            ),
            (server_fields(None, false), false),
        ] {
            let wire = Script::new(vec![(Endpoint::ServerInfo, true, reply(&fields))]);
            let result = launch(&wire, &identity, &cancel, &host, 1, Preferences::default());
            assert!(if changed {
                matches!(result, Err(Error::HostChanged))
            } else {
                matches!(result, Err(Error::NotPaired))
            });
            assert!(wire.steps.borrow().is_empty());
        }
    }
    #[test]
    fn malformed_pairing_proof_never_reaches_https_or_returns_trusted_host() {
        let identity = Identity::generate().unwrap();
        let server = Identity::generate().unwrap();
        let wire = Script::new(vec![
            (
                Endpoint::ServerInfo,
                false,
                reply(&server_fields(None, false)),
            ),
            (
                Endpoint::Pair,
                false,
                reply(&format!(
                    "<paired>1</paired><plaincert>{}</plaincert>",
                    identity::hex(&server.certificate_pem().unwrap())
                )),
            ),
            (
                Endpoint::Pair,
                false,
                reply("<paired>1</paired><challengeresponse>00</challengeresponse>"),
            ),
        ]);
        assert!(
            pair(
                &wire,
                &identity,
                &AtomicBool::new(false),
                "127.0.0.1:47989".parse().unwrap(),
                "1234"
            )
            .is_err()
        );
        assert!(wire.steps.borrow().is_empty());
        assert!(
            wire.queries
                .borrow()
                .iter()
                .flatten()
                .all(|(key, _)| key != "pin")
        );
    }
}

#[cfg(test)]
mod pairing_fixture {
    use super::*;
    use openssl::{
        hash::MessageDigest,
        sign::{Signer, Verifier},
        symm::{Cipher, Crypter, Mode},
    };
    use std::cell::RefCell;
    struct Transcript {
        stage: usize,
        key: [u8; 16],
        client: Option<X509>,
        answer: Vec<u8>,
    }
    struct HostFixture {
        server: Identity,
        state: RefCell<Transcript>,
        tamper_proof: bool,
    }
    fn crypt(bytes: &[u8], key: &[u8; 16], encrypt: bool) -> Vec<u8> {
        let mut cipher = Crypter::new(
            Cipher::aes_128_ecb(),
            if encrypt {
                Mode::Encrypt
            } else {
                Mode::Decrypt
            },
            key,
            None,
        )
        .unwrap();
        cipher.pad(false);
        let mut out = vec![0; bytes.len() + 16];
        let n = cipher.update(bytes, &mut out).unwrap();
        let tail = cipher.finalize(&mut out[n..]).unwrap();
        out.truncate(n + tail);
        out
    }
    fn hash(parts: &[&[u8]]) -> [u8; 32] {
        let mut sha = openssl::sha::Sha256::new();
        for p in parts {
            sha.update(p);
        }
        sha.finish()
    }
    impl Wire for HostFixture {
        fn get(
            &self,
            address: SocketAddr,
            trust: Option<(&Identity, &X509)>,
            endpoint: Endpoint,
            parameters: &[(&str, String)],
            _cancel: &AtomicBool,
            _timeout: Duration,
        ) -> net::Result<Vec<u8>> {
            let mut state = self.state.borrow_mut();
            let stage = state.stage;
            state.stage += 1;
            let value = |name: &str| {
                parameters
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.as_str())
                    .unwrap()
            };
            // Raw PIN never crosses the network, including the untrusted stages.
            assert!(!parameters.iter().any(|(key, _)| *key == "pin"));
            assert_eq!(trust.is_some(), stage >= 5);
            assert_eq!(address.port(), if stage >= 5 { 47984 } else { 47989 });
            if let Some((_, pin)) = trust {
                assert_eq!(
                    pin.to_der().unwrap(),
                    self.server.certificate.to_der().unwrap()
                );
            }
            let fields = match stage {
                0 | 6 => {
                    assert_eq!(endpoint, Endpoint::ServerInfo);
                    format!(
                        "<hostname>PC</hostname><uniqueid>test-host</uniqueid><appversion>7.1.431.-1</appversion><HttpsPort>47984</HttpsPort><ServerCodecModeSupport>1</ServerCodecModeSupport><PairStatus>{}</PairStatus><state>SUNSHINE_SERVER_FREE</state><currentgame>0</currentgame>",
                        u8::from(stage == 6)
                    )
                }
                1 => {
                    assert_eq!(endpoint, Endpoint::Pair);
                    assert_eq!(value("phrase"), "getservercert");
                    let salt = identity::unhex(value("salt"), 16).unwrap();
                    let digest = hash(&[&salt, b"1234"]);
                    state.key.copy_from_slice(&digest[..16]);
                    state.client = Some(
                        X509::from_pem(&identity::unhex(value("clientcert"), 16384).unwrap())
                            .unwrap(),
                    );
                    format!(
                        "<paired>1</paired><plaincert>{}</plaincert>",
                        identity::hex(&self.server.certificate_pem().unwrap())
                    )
                }
                2 => {
                    assert_eq!(endpoint, Endpoint::Pair);
                    let challenge = crypt(
                        &identity::unhex(value("clientchallenge"), 16).unwrap(),
                        &state.key,
                        false,
                    );
                    let mut response = hash(&[
                        &challenge,
                        self.server.certificate.signature().as_slice(),
                        &[3; 16],
                    ])
                    .to_vec();
                    response.extend([2; 16]);
                    format!(
                        "<paired>1</paired><challengeresponse>{}</challengeresponse>",
                        identity::hex(&crypt(&response, &state.key, true))
                    )
                }
                3 => {
                    assert_eq!(endpoint, Endpoint::Pair);
                    state.answer = crypt(
                        &identity::unhex(value("serverchallengeresp"), 32).unwrap(),
                        &state.key,
                        false,
                    );
                    let mut signer =
                        Signer::new(MessageDigest::sha256(), &self.server.key).unwrap();
                    signer.update(&[3; 16]).unwrap();
                    let mut proof = vec![3; 16];
                    proof.extend(signer.sign_to_vec().unwrap());
                    if self.tamper_proof {
                        proof[16] ^= 1;
                    }
                    format!(
                        "<paired>1</paired><pairingsecret>{}</pairingsecret>",
                        identity::hex(&proof)
                    )
                }
                4 => {
                    assert_eq!(endpoint, Endpoint::Pair);
                    let proof = identity::unhex(value("clientpairingsecret"), 16384).unwrap();
                    let client = state.client.as_ref().unwrap();
                    assert_eq!(
                        state.answer,
                        hash(&[&[2; 16], client.signature().as_slice(), &proof[..16]])
                    );
                    let public = client.public_key().unwrap();
                    let mut verify = Verifier::new(MessageDigest::sha256(), &public).unwrap();
                    verify.update(&proof[..16]).unwrap();
                    assert!(verify.verify(&proof[16..]).unwrap());
                    "<paired>1</paired>".into()
                }
                5 => {
                    assert_eq!(endpoint, Endpoint::Pair);
                    assert_eq!(value("phrase"), "pairchallenge");
                    "<paired>1</paired>".into()
                }
                _ => panic!("unexpected request after pairing"),
            };
            Ok(format!(r#"<root status_code="200">{fields}</root>"#).into_bytes())
        }
    }
    #[test]
    fn complete_pin_transcript_proves_both_peers_before_returning_a_saved_host_candidate() {
        let client = Identity::generate().unwrap();
        for tamper_proof in [false, true] {
            let fixture = HostFixture {
                server: Identity::generate().unwrap(),
                state: RefCell::new(Transcript {
                    stage: 0,
                    key: [0; 16],
                    client: None,
                    answer: Vec::new(),
                }),
                tamper_proof,
            };
            let result = pair(
                &fixture,
                &client,
                &AtomicBool::new(false),
                "127.0.0.1:47989".parse().unwrap(),
                "1234",
            );
            if tamper_proof {
                assert!(matches!(
                    result,
                    Err(Error::Pairing(identity::Error::Authentication))
                ));
                assert_eq!(fixture.state.borrow().stage, 4);
            } else {
                let host = result.unwrap();
                assert!(host.valid());
                assert_eq!(host.server_id.as_deref(), Some("test-host"));
                assert_eq!(fixture.state.borrow().stage, 7);
            }
        }
    }
}
