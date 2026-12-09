//! Port of qt/src/auth/TokenStore.{h,cpp} (`TokenStore` trait, `KeyringTokenStore`,
//! `MemoryTokenStore`). The `StreamTokens`/`LoginRegion` JSON codec from
//! qt/src/auth/AuthTypes.h and TokenStore.cpp lives in [`nexus_proto::auth_types`].
//!
//! The Qt production store (`SettingsTokenStore`) wrote secrets to plain `QSettings`.
//! Per docs/archive/PORTING_PLAN.md section 2 the Rust port keeps them in the OS credential store
//! through the `keyring` crate (macOS Keychain first). Every operation can therefore
//! fail, so the trait returns `Result` where the C++ was `void`/infallible; keyring
//! failures map to `Error::TokenStore`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};

use crate::{Error, Result};

// `LoginRegion`, `StreamTokens` and `preferred_region` are owned by nexus-proto
// (`auth_types`); they are re-exported here so the token store API reads as in the C++.
pub use nexus_proto::auth_types::{LoginRegion, StreamTokens, preferred_region};

/// Abstract credential store. An absent value reads back as an empty string (the C++
/// `QString()` convention), so `has_session` is "a refresh token exists".
pub trait TokenStore: Send + Sync {
    fn save_msa_token(&self, token: &str) -> Result<()>;
    fn load_msa_token(&self) -> Result<String>;

    fn save_refresh_token(&self, token: &str) -> Result<()>;
    fn load_refresh_token(&self) -> Result<String>;

    /// `expires_at == None` mirrors an invalid `QDateTime`: the token is never fresh.
    fn save_lpt_token(&self, token: &str, expires_at: Option<DateTime<Utc>>) -> Result<()>;
    fn load_lpt_token(&self) -> Result<String>;
    fn lpt_token_is_fresh(&self) -> Result<bool>;

    fn save_stream_tokens(&self, tokens: &StreamTokens) -> Result<()>;
    fn load_stream_tokens(&self) -> Result<StreamTokens>;

    fn clear_all(&self) -> Result<()>;

    fn has_session(&self) -> Result<bool> {
        Ok(!self.load_refresh_token()?.is_empty())
    }
}

#[derive(Debug, Default)]
struct MemoryState {
    msa_token: String,
    refresh_token: String,
    lpt_token: String,
    lpt_expiry: Option<DateTime<Utc>>,
    stream_tokens: StreamTokens,
}

/// In-memory store used by unit tests and previews. Port of `MemoryTokenStore`.
#[derive(Debug, Default)]
pub struct MemoryTokenStore {
    state: Mutex<MemoryState>,
}

impl MemoryTokenStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl TokenStore for MemoryTokenStore {
    fn save_msa_token(&self, token: &str) -> Result<()> {
        self.lock().msa_token = token.to_owned();
        Ok(())
    }

    fn load_msa_token(&self) -> Result<String> {
        Ok(self.lock().msa_token.clone())
    }

    fn save_refresh_token(&self, token: &str) -> Result<()> {
        self.lock().refresh_token = token.to_owned();
        Ok(())
    }

    fn load_refresh_token(&self) -> Result<String> {
        Ok(self.lock().refresh_token.clone())
    }

    fn save_lpt_token(&self, token: &str, expires_at: Option<DateTime<Utc>>) -> Result<()> {
        let mut state = self.lock();
        state.lpt_token = token.to_owned();
        state.lpt_expiry = expires_at;
        Ok(())
    }

    fn load_lpt_token(&self) -> Result<String> {
        Ok(self.lock().lpt_token.clone())
    }

    /// Unlike the settings/keyring store, the C++ memory store also requires a
    /// non-empty token.
    fn lpt_token_is_fresh(&self) -> Result<bool> {
        let state = self.lock();
        Ok(!state.lpt_token.is_empty()
            && state.lpt_expiry.is_some_and(|expiry| expiry > Utc::now()))
    }

    fn save_stream_tokens(&self, tokens: &StreamTokens) -> Result<()> {
        self.lock().stream_tokens = tokens.clone();
        Ok(())
    }

    fn load_stream_tokens(&self) -> Result<StreamTokens> {
        Ok(self.lock().stream_tokens.clone())
    }

    fn clear_all(&self) -> Result<()> {
        *self.lock() = MemoryState::default();
        Ok(())
    }
}

/// Keychain service name under which [`KeyringTokenStore`] files its entries.
pub const KEYRING_SERVICE: &str = "nexusos";

const KEY_MSA_TOKEN: &str = "msa_token";
const KEY_REFRESH_TOKEN: &str = "refresh_token";
const KEY_LPT_TOKEN: &str = "lpt_token";
const KEY_LPT_EXPIRY: &str = "lpt_expiry";
const KEY_STREAM_TOKENS: &str = "stream_tokens";
const KEY_BUNDLE: &str = "credentials_v1";
type Credentials = HashMap<String, String>;

/// Prefix of a [`KEY_BUNDLE`] value that points at chunk items instead of holding the
/// JSON itself: `chunks:<generation>:<count>`. JSON always starts with `{`, so the two
/// never collide.
const CHUNK_HEADER: &str = "chunks:";

/// Largest value one OS credential item accepts, in UTF-16 code units. Windows
/// Credential Manager caps the blob at 2560 bytes and `keyring` stores UTF-16, so a
/// full token bundle has to be split there. Elsewhere one item holds the whole bundle,
/// which keeps macOS to a single Keychain item (and a single unlock prompt).
#[cfg(windows)]
const MAX_ITEM_UNITS: usize = 1280;
#[cfg(not(windows))]
const MAX_ITEM_UNITS: usize = usize::MAX;

fn chunk_key(generation: u8, index: usize) -> String {
    format!("{KEY_BUNDLE}.{generation}.{index}")
}

/// Splits `value` on char boundaries into pieces of at most `max_units` UTF-16 units.
fn split_utf16(value: &str, max_units: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let (mut start, mut units) = (0, 0);
    for (at, ch) in value.char_indices() {
        if units + ch.len_utf16() > max_units {
            pieces.push(&value[start..at]);
            (start, units) = (at, 0);
        }
        units += ch.len_utf16();
    }
    pieces.push(&value[start..]);
    pieces
}

/// Where the bundle currently lives: inline in [`KEY_BUNDLE`], or in `count` chunk
/// items of `generation`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Layout {
    generation: u8,
    count: usize,
}

fn parse_header(raw: &str) -> Option<Layout> {
    let (generation, count) = raw.strip_prefix(CHUNK_HEADER)?.split_once(':')?;
    Some(Layout {
        generation: generation.parse().ok().filter(|g| *g <= 1)?,
        count: count.parse().ok().filter(|c| *c > 0)?,
    })
}

#[derive(Clone, Debug, PartialEq)]
struct Cached {
    values: Credentials,
    layout: Layout,
}

/// Where a [`KeyringTokenStore`] keeps its items: the OS keychain, a private file, or
/// (on iOS) the app's Keychain through the Swift host. `read` returns `""` for a missing
/// item and `remove` of a missing item succeeds.
pub trait CredentialBackend: Send + Sync {
    fn read(&self, key: &str) -> Result<String>;
    fn write(&self, key: &str, value: &str) -> Result<()>;
    fn remove(&self, key: &str) -> Result<()>;
}

struct OsCredentials {
    service: String,
}

impl OsCredentials {
    fn entry(&self, key: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(&self.service, key)
            .map_err(|e| Error::TokenStore(format!("{key}: {e}")))
    }
}

impl CredentialBackend for OsCredentials {
    fn read(&self, key: &str) -> Result<String> {
        match self.entry(key)?.get_password() {
            Ok(value) => Ok(value),
            Err(keyring::Error::NoEntry) => Ok(String::new()),
            Err(e) => Err(Error::TokenStore(format!("read {key}: {e}"))),
        }
    }

    fn write(&self, key: &str, value: &str) -> Result<()> {
        self.entry(key)?
            .set_password(value)
            .map_err(|e| Error::TokenStore(format!("write {key}: {e}")))
    }

    fn remove(&self, key: &str) -> Result<()> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(Error::TokenStore(format!("delete {key}: {e}"))),
        }
    }
}

/// NexusOS: credentials in a private JSON file (`0600`), used when the desktop keyring
/// does not answer (no Secret Service, a locked wallet whose unlock prompt cannot be
/// shown — e.g. under gamescope — or a hung D-Bus call). Only the current user can read
/// it; it never leaves the device and is removed by `nexusos --uninstall --purge`.
pub struct FileCredentials {
    path: std::path::PathBuf,
    lock: Mutex<()>,
}

impl FileCredentials {
    pub fn new(path: impl Into<std::path::PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
        }
    }

    fn load_map(&self) -> Result<Credentials> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) if text.trim().is_empty() => Ok(Credentials::new()),
            Ok(text) => serde_json::from_str(&text)
                .map_err(|_| Error::TokenStore("invalid credential file".into())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Credentials::new()),
            Err(e) => Err(Error::TokenStore(format!("read credential file: {e}"))),
        }
    }

    fn save_map(&self, map: &Credentials) -> Result<()> {
        use std::io::Write as _;
        let err = |e: std::io::Error| Error::TokenStore(format!("write credential file: {e}"));
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(err)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                options.mode(0o600);
            }
            let mut file = options.open(&tmp).map_err(err)?;
            file.write_all(serde_json::to_string(map)?.as_bytes())
                .map_err(err)?;
            file.sync_all().map_err(err)?;
        }
        std::fs::rename(&tmp, &self.path).map_err(err)
    }
}

impl CredentialBackend for FileCredentials {
    fn read(&self, key: &str) -> Result<String> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        Ok(self.load_map()?.get(key).cloned().unwrap_or_default())
    }

    fn write(&self, key: &str, value: &str) -> Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut map = self.load_map()?;
        map.insert(key.to_owned(), value.to_owned());
        self.save_map(&map)
    }

    fn remove(&self, key: &str) -> Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut map = self.load_map()?;
        if map.remove(key).is_some() {
            if map.is_empty() {
                let _ = std::fs::remove_file(&self.path);
                return Ok(());
            }
            self.save_map(&map)?;
        }
        Ok(())
    }
}

/// NexusOS: runs keyring calls on a worker thread with a deadline. A call that does not
/// return in time (typically a wallet unlock prompt nobody can see) fails instead of
/// blocking start-up forever, and every later call fails at once.
struct TimedCredentials {
    inner: Arc<dyn CredentialBackend>,
    timeout: std::time::Duration,
    dead: Arc<std::sync::atomic::AtomicBool>,
}

impl TimedCredentials {
    fn call<T: Send + 'static>(
        &self,
        what: &str,
        f: impl FnOnce(&dyn CredentialBackend) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        use std::sync::atomic::Ordering;
        if self.dead.load(Ordering::Relaxed) {
            return Err(Error::TokenStore("keyring unavailable".into()));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let inner = Arc::clone(&self.inner);
        let spawned = std::thread::Builder::new()
            .name("keyring-call".into())
            .spawn(move || {
                let _ = tx.send(f(inner.as_ref()));
            });
        if spawned.is_err() {
            return Err(Error::TokenStore("cannot start keyring call".into()));
        }
        match rx.recv_timeout(self.timeout) {
            Ok(result) => result,
            Err(_) => {
                self.dead.store(true, Ordering::Relaxed);
                tracing::warn!(target: "TokenStore", what, "keyring did not answer in time");
                Err(Error::Timeout(format!("keyring {what}")))
            }
        }
    }
}

impl CredentialBackend for TimedCredentials {
    fn read(&self, key: &str) -> Result<String> {
        let key = key.to_owned();
        self.call("read", move |b| b.read(&key))
    }
    fn write(&self, key: &str, value: &str) -> Result<()> {
        let (key, value) = (key.to_owned(), value.to_owned());
        self.call("write", move |b| b.write(&key, &value))
    }
    fn remove(&self, key: &str) -> Result<()> {
        let key = key.to_owned();
        self.call("remove", move |b| b.remove(&key))
    }
}

/// Which credential storage NexusOS picked (see [`select_token_store`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreKind {
    Keyring,
    File,
}

/// NexusOS: picks the credential store once at start-up, *before* the window opens so a
/// wallet prompt is visible on the desktop.
///
/// * `file` already exists → keep using it (no keyring wait on every launch).
/// * The keyring answers a read within `probe_timeout` → keyring (calls time out later too).
/// * Otherwise → the `0600` file at `file`.
pub fn select_token_store(
    file: &std::path::Path,
    probe_timeout: std::time::Duration,
) -> (KeyringTokenStore, StoreKind) {
    if file.exists() {
        return (KeyringTokenStore::with_file(file), StoreKind::File);
    }
    let timed = TimedCredentials {
        inner: Arc::new(OsCredentials {
            service: KEYRING_SERVICE.to_owned(),
        }),
        timeout: probe_timeout,
        dead: Arc::default(),
    };
    match timed.read(KEY_BUNDLE) {
        Ok(_) => {
            let store = KeyringTokenStore {
                service: KEYRING_SERVICE.to_owned(),
                backend: Arc::new(TimedCredentials {
                    timeout: std::time::Duration::from_secs(20),
                    ..timed
                }),
                max_item_units: MAX_ITEM_UNITS,
                cache: Arc::new(Mutex::new(None)),
            };
            (store, StoreKind::Keyring)
        }
        Err(error) => {
            tracing::warn!(
                target: "TokenStore",
                "system keyring unavailable ({error}); storing sign-in in a private file instead"
            );
            (KeyringTokenStore::with_file(file), StoreKind::File)
        }
    }
}

/// One Keychain item for all credentials (split into chunk items where the platform
/// caps item size), loaded once per store and shared by clones. An absent bundle is a
/// fresh, signed-out session.
#[derive(Clone)]
pub struct KeyringTokenStore {
    service: String,
    backend: Arc<dyn CredentialBackend>,
    max_item_units: usize,
    cache: Arc<Mutex<Option<Cached>>>,
}

impl std::fmt::Debug for KeyringTokenStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyringTokenStore")
            .field("service", &self.service)
            .finish_non_exhaustive()
    }
}

impl Default for KeyringTokenStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyringTokenStore {
    pub fn new() -> Self {
        Self::with_service(KEYRING_SERVICE)
    }

    pub fn with_service(service: &str) -> Self {
        Self {
            service: service.to_owned(),
            backend: Arc::new(OsCredentials {
                service: service.to_owned(),
            }),
            max_item_units: MAX_ITEM_UNITS,
            cache: Arc::new(Mutex::new(None)),
        }
    }

    pub fn service(&self) -> &str {
        &self.service
    }

    /// NexusOS: the same bundle format over a caller-provided backend (the iOS app's
    /// Keychain). Items are not split, so the backend must accept large values.
    pub fn with_backend(name: &str, backend: Arc<dyn CredentialBackend>) -> Self {
        Self {
            service: name.to_owned(),
            backend,
            max_item_units: usize::MAX,
            cache: Arc::new(Mutex::new(None)),
        }
    }

    /// NexusOS: the same bundle format, stored in a private `0600` file.
    pub fn with_file(path: &std::path::Path) -> Self {
        Self {
            service: format!("file:{}", path.display()),
            backend: Arc::new(FileCredentials::new(path)),
            max_item_units: usize::MAX,
            cache: Arc::new(Mutex::new(None)),
        }
    }

    fn load(&self) -> Result<Cached> {
        let raw = self.backend.read(KEY_BUNDLE)?;
        if raw.is_empty() {
            return Ok(Cached {
                values: Credentials::new(),
                layout: Layout::default(),
            });
        }
        let (json, layout) = match parse_header(&raw) {
            Some(layout) => {
                let mut json = String::new();
                for index in 0..layout.count {
                    let piece = self.backend.read(&chunk_key(layout.generation, index))?;
                    if piece.is_empty() {
                        return Err(Error::TokenStore("incomplete credential bundle".into()));
                    }
                    json.push_str(&piece);
                }
                (json, layout)
            }
            None => (raw, Layout::default()),
        };
        let values = serde_json::from_str(&json)
            .map_err(|_| Error::TokenStore("invalid credential bundle".into()))?;
        Ok(Cached { values, layout })
    }

    /// Writes `values` and returns the layout they now occupy. Chunks go to the
    /// generation `old` does not use and the header is written last, so a failure
    /// part-way leaves the previous bundle readable.
    fn persist(&self, values: &Credentials, old: Layout) -> Result<Layout> {
        let json = serde_json::to_string(values)?;
        let pieces = split_utf16(&json, self.max_item_units);
        let layout = if pieces.len() == 1 {
            self.backend.write(KEY_BUNDLE, &json)?;
            Layout {
                generation: old.generation,
                count: 0,
            }
        } else {
            let generation = 1 - old.generation;
            for (index, piece) in pieces.iter().enumerate() {
                self.backend.write(&chunk_key(generation, index), piece)?;
            }
            self.backend.write(
                KEY_BUNDLE,
                &format!("{CHUNK_HEADER}{generation}:{}", pieces.len()),
            )?;
            Layout {
                generation,
                count: pieces.len(),
            }
        };
        self.remove_chunks(old);
        Ok(layout)
    }

    /// Best effort: a chunk is unreachable once no header names its generation.
    fn remove_chunks(&self, layout: Layout) {
        for index in 0..layout.count {
            if let Err(e) = self.backend.remove(&chunk_key(layout.generation, index)) {
                tracing::warn!(target: "Auth", "leaving stale credential chunk: {e}");
            }
        }
    }

    fn cached<'a>(&self, cache: &'a mut Option<Cached>) -> Result<&'a mut Cached> {
        if cache.is_none() {
            *cache = Some(self.load()?);
        }
        Ok(cache.as_mut().unwrap())
    }

    fn read(&self, key: &str) -> Result<String> {
        let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        Ok(self
            .cached(&mut cache)?
            .values
            .get(key)
            .cloned()
            .unwrap_or_default())
    }

    fn update(&self, changes: &[(&str, &str)]) -> Result<()> {
        let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        let cached = self.cached(&mut cache)?;
        let mut values = cached.values.clone();
        for (key, value) in changes {
            if value.is_empty() {
                values.remove(*key);
            } else {
                values.insert((*key).to_owned(), (*value).to_owned());
            }
        }
        if cached.values != values {
            cached.layout = self.persist(&values, cached.layout)?;
            cached.values = values;
        }
        Ok(())
    }

    fn write(&self, key: &str, value: &str) -> Result<()> {
        self.update(&[(key, value)])
    }
}

impl TokenStore for KeyringTokenStore {
    fn save_msa_token(&self, token: &str) -> Result<()> {
        self.write(KEY_MSA_TOKEN, token)
    }

    fn load_msa_token(&self) -> Result<String> {
        self.read(KEY_MSA_TOKEN)
    }

    fn save_refresh_token(&self, token: &str) -> Result<()> {
        self.write(KEY_REFRESH_TOKEN, token)
    }

    fn load_refresh_token(&self) -> Result<String> {
        self.read(KEY_REFRESH_TOKEN)
    }

    fn save_lpt_token(&self, token: &str, expires_at: Option<DateTime<Utc>>) -> Result<()> {
        // Qt stored `expiresAt.toString(Qt::ISODate)`, or empty for an invalid date.
        let expiry = expires_at.map(|at| at.to_rfc3339()).unwrap_or_default();
        self.update(&[(KEY_LPT_TOKEN, token), (KEY_LPT_EXPIRY, &expiry)])
    }

    fn load_lpt_token(&self) -> Result<String> {
        self.read(KEY_LPT_TOKEN)
    }

    fn lpt_token_is_fresh(&self) -> Result<bool> {
        let raw = self.read(KEY_LPT_EXPIRY)?;
        if raw.is_empty() {
            return Ok(false);
        }
        Ok(DateTime::parse_from_rfc3339(&raw)
            .map(|expiry| expiry.with_timezone(&Utc) > Utc::now())
            .unwrap_or(false))
    }

    fn save_stream_tokens(&self, tokens: &StreamTokens) -> Result<()> {
        let json = serde_json::to_string(&tokens.to_json())?;
        self.write(KEY_STREAM_TOKENS, &json)
    }

    fn load_stream_tokens(&self) -> Result<StreamTokens> {
        let raw = self.read(KEY_STREAM_TOKENS)?;
        if raw.is_empty() {
            return Ok(StreamTokens::default());
        }
        match serde_json::from_str::<serde_json::Value>(&raw) {
            Ok(value) if value.is_object() => Ok(StreamTokens::from_json(&value)),
            Ok(_) | Err(_) => {
                tracing::warn!(target: "Auth", "stored stream tokens are not a JSON object; ignoring");
                Ok(StreamTokens::default())
            }
        }
    }

    fn clear_all(&self) -> Result<()> {
        let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        let layout = match cache.as_ref() {
            Some(cached) => cached.layout,
            None => parse_header(&self.backend.read(KEY_BUNDLE)?).unwrap_or_default(),
        };
        self.backend.remove(KEY_BUNDLE)?;
        *cache = Some(Cached {
            values: Credentials::new(),
            layout: Layout::default(),
        });
        self.remove_chunks(layout);
        Ok(())
    }
}

#[cfg(test)]
mod nexus_store_tests {
    use super::*;

    struct Hang;
    impl CredentialBackend for Hang {
        fn read(&self, _: &str) -> Result<String> {
            std::thread::sleep(std::time::Duration::from_secs(30));
            Ok(String::new())
        }
        fn write(&self, _: &str, _: &str) -> Result<()> {
            Ok(())
        }
        fn remove(&self, _: &str) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn hung_keyring_times_out_and_stays_dead() {
        let t = TimedCredentials {
            inner: Arc::new(Hang),
            timeout: std::time::Duration::from_millis(50),
            dead: Arc::default(),
        };
        let start = std::time::Instant::now();
        assert!(matches!(t.read("x"), Err(Error::Timeout(_))));
        assert!(t.read("x").is_err());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn file_store_round_trips_with_private_permissions() {
        let dir = std::env::temp_dir().join(format!("nexus-cred-{}", std::process::id()));
        let path = dir.join("credentials.json");
        let store = KeyringTokenStore::with_file(&path);
        assert_eq!(store.load_refresh_token().unwrap(), "");
        store.save_refresh_token("R").unwrap();
        assert_eq!(
            KeyringTokenStore::with_file(&path)
                .load_refresh_token()
                .unwrap(),
            "R"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // An existing file is chosen without touching the keyring.
        let (_, kind) = select_token_store(&path, std::time::Duration::from_millis(1));
        assert_eq!(kind, StoreKind::File);
        store.clear_all().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[derive(Default)]
    struct FakeCredentials {
        values: Mutex<Credentials>,
        reads: Mutex<Vec<String>>,
        fail_write: std::sync::atomic::AtomicBool,
    }

    impl CredentialBackend for FakeCredentials {
        fn read(&self, key: &str) -> Result<String> {
            self.reads.lock().unwrap().push(key.to_owned());
            Ok(self
                .values
                .lock()
                .unwrap()
                .get(key)
                .cloned()
                .unwrap_or_default())
        }
        fn write(&self, key: &str, value: &str) -> Result<()> {
            if self.fail_write.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(Error::TokenStore("write denied".into()));
            }
            self.values
                .lock()
                .unwrap()
                .insert(key.to_owned(), value.to_owned());
            Ok(())
        }
        fn remove(&self, key: &str) -> Result<()> {
            self.values.lock().unwrap().remove(key);
            Ok(())
        }
    }

    fn fake_store(backend: &Arc<FakeCredentials>) -> KeyringTokenStore {
        chunked_store(backend, usize::MAX)
    }

    fn chunked_store(backend: &Arc<FakeCredentials>, max_item_units: usize) -> KeyringTokenStore {
        KeyringTokenStore {
            service: "test".into(),
            backend: backend.clone(),
            max_item_units,
            cache: Arc::new(Mutex::new(None)),
        }
    }

    fn stored_keys(backend: &FakeCredentials) -> Vec<String> {
        let mut keys: Vec<_> = backend.values.lock().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    }

    #[test]
    fn split_utf16_respects_char_boundaries_and_limit() {
        assert_eq!(split_utf16("", 4), [""]);
        assert_eq!(split_utf16("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        // "é" is one unit, "😀" two: never split a surrogate pair.
        assert_eq!(split_utf16("é😀😀a", 3), ["é😀", "😀a"]);
        assert_eq!(split_utf16("abc", usize::MAX), ["abc"]);
    }

    #[test]
    fn oversized_bundle_is_split_across_items_and_reassembled() {
        let backend = Arc::new(FakeCredentials::default());
        let store = chunked_store(&backend, 64);
        store.save_refresh_token(&"R".repeat(300)).unwrap();
        store.save_stream_tokens(&sample_tokens()).unwrap();
        assert!(
            backend
                .values
                .lock()
                .unwrap()
                .values()
                .all(|v| v.encode_utf16().count() <= 64)
        );
        assert!(backend.values.lock().unwrap()[KEY_BUNDLE].starts_with(CHUNK_HEADER));

        let restarted = chunked_store(&backend, 64);
        assert_eq!(restarted.load_refresh_token().unwrap(), "R".repeat(300));
        assert_eq!(restarted.load_stream_tokens().unwrap(), sample_tokens());

        // Rewriting moves to the other generation and drops the old chunks.
        let before = stored_keys(&backend);
        restarted.save_msa_token("MSA").unwrap();
        let after = stored_keys(&backend);
        assert!(
            before
                .iter()
                .filter(|k| *k != KEY_BUNDLE)
                .all(|k| !after.contains(k))
        );

        // Shrinking back below the limit stores inline and leaves no chunks.
        let roomy = chunked_store(&backend, usize::MAX);
        roomy.save_refresh_token("R").unwrap();
        assert_eq!(stored_keys(&backend), [KEY_BUNDLE]);
        assert_eq!(chunked_store(&backend, 64).load_msa_token().unwrap(), "MSA");
    }

    #[test]
    fn sign_out_removes_every_chunk() {
        let backend = Arc::new(FakeCredentials::default());
        chunked_store(&backend, 32)
            .save_stream_tokens(&sample_tokens())
            .unwrap();
        assert!(stored_keys(&backend).len() > 2);
        // A fresh process signs out without having loaded the bundle first.
        chunked_store(&backend, 32).clear_all().unwrap();
        assert!(backend.values.lock().unwrap().is_empty());
    }

    #[test]
    fn failed_chunked_write_keeps_previous_bundle_readable() {
        use std::sync::atomic::Ordering;
        let backend = Arc::new(FakeCredentials::default());
        let store = chunked_store(&backend, 32);
        store.save_stream_tokens(&sample_tokens()).unwrap();
        backend.fail_write.store(true, Ordering::Relaxed);
        assert!(store.save_refresh_token(&"R".repeat(100)).is_err());
        let restarted = chunked_store(&backend, 32);
        assert_eq!(restarted.load_stream_tokens().unwrap(), sample_tokens());
        assert_eq!(restarted.load_refresh_token().unwrap(), "");
    }

    #[test]
    fn missing_chunk_is_an_error_not_a_signed_out_session() {
        let backend = Arc::new(FakeCredentials::default());
        chunked_store(&backend, 32)
            .save_stream_tokens(&sample_tokens())
            .unwrap();
        let header = backend.values.lock().unwrap()[KEY_BUNDLE].clone();
        let layout = parse_header(&header).unwrap();
        backend.remove(&chunk_key(layout.generation, 1)).unwrap();
        assert!(chunked_store(&backend, 32).load_stream_tokens().is_err());
    }

    #[test]
    fn bundle_is_read_once_across_startup_and_clones() {
        let backend = Arc::new(FakeCredentials::default());
        backend
            .write(KEY_BUNDLE, r#"{"refresh_token":"R1"}"#)
            .unwrap();
        let store = fake_store(&backend);
        store.load_stream_tokens().unwrap();
        assert!(store.has_session().unwrap());
        assert_eq!(store.clone().load_refresh_token().unwrap(), "R1");
        store.save_msa_token("MSA").unwrap();
        store.save_refresh_token("R2").unwrap();
        store.save_stream_tokens(&sample_tokens()).unwrap();
        assert_eq!(*backend.reads.lock().unwrap(), [KEY_BUNDLE]);
        let restarted = fake_store(&backend);
        assert_eq!(restarted.load_refresh_token().unwrap(), "R2");
        assert_eq!(restarted.load_stream_tokens().unwrap(), sample_tokens());
    }

    #[test]
    fn fresh_install_only_reads_the_bundle_without_creating_entries() {
        let backend = Arc::new(FakeCredentials::default());
        let store = fake_store(&backend);
        assert!(!store.has_session().unwrap());
        assert_eq!(store.load_stream_tokens().unwrap(), StreamTokens::default());
        assert_eq!(*backend.reads.lock().unwrap(), [KEY_BUNDLE]);
        assert!(backend.values.lock().unwrap().is_empty());
    }

    #[test]
    fn sign_out_removes_the_bundle_and_clears_shared_memory() {
        let backend = Arc::new(FakeCredentials::default());
        let store = fake_store(&backend);
        store.save_refresh_token("R1").unwrap();
        store.save_stream_tokens(&sample_tokens()).unwrap();
        let clone = store.clone();
        store.clear_all().unwrap();
        assert!(!clone.has_session().unwrap());
        assert_eq!(clone.load_stream_tokens().unwrap(), StreamTokens::default());
        assert!(!fake_store(&backend).has_session().unwrap());
        assert!(backend.values.lock().unwrap().is_empty());
        store.clear_all().unwrap();
    }

    #[test]
    fn failed_writes_preserve_the_bundle_and_cached_state() {
        use std::sync::atomic::Ordering;
        let backend = Arc::new(FakeCredentials::default());
        let store = fake_store(&backend);
        store.save_refresh_token("R1").unwrap();
        let previous = backend.values.lock().unwrap()[KEY_BUNDLE].clone();
        backend.fail_write.store(true, Ordering::Relaxed);
        assert!(store.save_refresh_token("R2").is_err());
        assert_eq!(store.load_refresh_token().unwrap(), "R1");
        assert_eq!(backend.values.lock().unwrap()[KEY_BUNDLE], previous);
    }

    #[test]
    fn malformed_bundle_is_not_silently_overwritten() {
        let backend = Arc::new(FakeCredentials::default());
        backend.write(KEY_BUNDLE, "broken").unwrap();
        let store = fake_store(&backend);
        assert!(store.load_refresh_token().is_err());
        assert!(store.save_refresh_token("R2").is_err());
        assert_eq!(backend.values.lock().unwrap()[KEY_BUNDLE], "broken");
    }

    fn sample_tokens() -> StreamTokens {
        StreamTokens {
            xhome_token: "XHOME".into(),
            xhome_host: "xhome.gssv-play-prod.xboxlive.com".into(),
            xcloud_token: "XCLOUD".into(),
            xcloud_host: "xgpuweb.gssv-play-prod.xboxlive.com".into(),
            xcloud_f2p_token: "F2P".into(),
            xcloud_f2p_host: "xgpuwebf2p.gssv-play-prod.xboxlive.com".into(),
            web_token: "WEBXSTS".into(),
            web_token_uhs: "U".into(),
            xcloud_regions: vec![
                LoginRegion {
                    name: "weu".into(),
                    base_uri: "https://weu.gssv-play-prod.xboxlive.com".into(),
                    is_default: true,
                },
                LoginRegion {
                    name: "eus".into(),
                    base_uri: "https://eus.gssv-play-prod.xboxlive.com".into(),
                    is_default: false,
                },
            ],
            expires_at: 1_700_000_000,
        }
    }

    #[test]
    fn memory_store_round_trips_msa_and_refresh_tokens() {
        let store = MemoryTokenStore::new();
        assert_eq!(store.load_msa_token().unwrap(), "");
        assert_eq!(store.load_refresh_token().unwrap(), "");
        assert!(!store.has_session().unwrap());

        store.save_msa_token("MSA").unwrap();
        store.save_refresh_token("REFRESH").unwrap();
        assert_eq!(store.load_msa_token().unwrap(), "MSA");
        assert_eq!(store.load_refresh_token().unwrap(), "REFRESH");
        assert!(store.has_session().unwrap());
    }

    #[test]
    fn memory_store_lpt_freshness() {
        let store = MemoryTokenStore::new();
        assert!(!store.lpt_token_is_fresh().unwrap());

        store
            .save_lpt_token("LPT", Some(Utc::now() + Duration::hours(1)))
            .unwrap();
        assert_eq!(store.load_lpt_token().unwrap(), "LPT");
        assert!(store.lpt_token_is_fresh().unwrap());

        store
            .save_lpt_token("LPT", Some(Utc::now() - Duration::seconds(1)))
            .unwrap();
        assert!(!store.lpt_token_is_fresh().unwrap());

        // Invalid QDateTime -> never fresh.
        store.save_lpt_token("LPT", None).unwrap();
        assert!(!store.lpt_token_is_fresh().unwrap());

        // Future expiry but empty token -> not fresh (MemoryTokenStore::lptTokenIsFresh).
        store
            .save_lpt_token("", Some(Utc::now() + Duration::hours(1)))
            .unwrap();
        assert!(!store.lpt_token_is_fresh().unwrap());
    }

    #[test]
    fn memory_store_round_trips_stream_tokens_and_clears() {
        let store = MemoryTokenStore::new();
        assert_eq!(store.load_stream_tokens().unwrap(), StreamTokens::default());
        assert!(!store.load_stream_tokens().unwrap().is_valid());

        let tokens = sample_tokens();
        store.save_stream_tokens(&tokens).unwrap();
        assert_eq!(store.load_stream_tokens().unwrap(), tokens);
        assert!(store.load_stream_tokens().unwrap().is_valid());

        store.save_msa_token("MSA").unwrap();
        store.save_refresh_token("REFRESH").unwrap();
        store
            .save_lpt_token("LPT", Some(Utc::now() + Duration::hours(1)))
            .unwrap();
        store.clear_all().unwrap();

        assert_eq!(store.load_msa_token().unwrap(), "");
        assert_eq!(store.load_refresh_token().unwrap(), "");
        assert_eq!(store.load_lpt_token().unwrap(), "");
        assert!(!store.lpt_token_is_fresh().unwrap());
        assert_eq!(store.load_stream_tokens().unwrap(), StreamTokens::default());
        assert!(!store.has_session().unwrap());
    }

    #[test]
    fn memory_store_is_shareable_as_dyn() {
        let store: std::sync::Arc<dyn TokenStore> = std::sync::Arc::new(MemoryTokenStore::new());
        store.save_refresh_token("R").unwrap();
        assert!(store.has_session().unwrap());
    }

    #[test]
    fn stream_tokens_json_uses_cpp_keys() {
        let json = sample_tokens().to_json();
        assert_eq!(
            json,
            serde_json::json!({
                "xhomeToken": "XHOME",
                "xhomeHost": "xhome.gssv-play-prod.xboxlive.com",
                "xcloudToken": "XCLOUD",
                "xcloudHost": "xgpuweb.gssv-play-prod.xboxlive.com",
                "xcloudF2PToken": "F2P",
                "xcloudF2PHost": "xgpuwebf2p.gssv-play-prod.xboxlive.com",
                "webToken": "WEBXSTS",
                "webTokenUHS": "U",
                "xcloudRegions": [
                    {"name": "weu", "baseUri": "https://weu.gssv-play-prod.xboxlive.com", "isDefault": true},
                    {"name": "eus", "baseUri": "https://eus.gssv-play-prod.xboxlive.com", "isDefault": false}
                ],
                "expiresAt": 1_700_000_000_i64
            })
        );
        // serde derive and the hand-written codec agree.
        assert_eq!(serde_json::to_value(sample_tokens()).unwrap(), json);
        assert_eq!(
            serde_json::from_value::<StreamTokens>(json.clone()).unwrap(),
            sample_tokens()
        );
        assert_eq!(StreamTokens::from_json(&json), sample_tokens());
    }

    #[test]
    fn stream_tokens_from_json_tolerates_missing_and_mistyped_keys() {
        let value =
            serde_json::json!({"xcloudToken": "X", "xcloudRegions": "nope", "webTokenUHS": 5});
        let tokens = StreamTokens::from_json(&value);
        assert_eq!(tokens.xcloud_token, "X");
        assert_eq!(tokens.web_token_uhs, "");
        assert!(tokens.xcloud_regions.is_empty());
        assert!(tokens.is_valid());

        let region = LoginRegion::from_json(&serde_json::json!({"name": "weu"}));
        assert_eq!(
            region,
            LoginRegion {
                name: "weu".into(),
                ..LoginRegion::default()
            }
        );
    }

    #[test]
    fn preferred_region_honours_pin_then_default_then_first() {
        let regions = sample_tokens().xcloud_regions;
        assert_eq!(preferred_region(&regions, "eus").name, "eus");
        assert_eq!(preferred_region(&regions, "").name, "weu");
        assert_eq!(preferred_region(&regions, "nope").name, "weu");

        let no_default: Vec<LoginRegion> = regions
            .iter()
            .cloned()
            .map(|r| LoginRegion {
                is_default: false,
                ..r
            })
            .collect();
        assert_eq!(preferred_region(&no_default, "").name, "weu");
        assert_eq!(preferred_region(&[], "weu"), LoginRegion::default());
    }

    #[test]
    fn keyring_store_defaults_to_xcloud_rs_service() {
        assert_eq!(KeyringTokenStore::new().service(), "nexusos");
        assert_eq!(KeyringTokenStore::default().service(), KEYRING_SERVICE);
        assert_eq!(KeyringTokenStore::with_service("other").service(), "other");
    }

    /// Needs a real keychain (and on macOS a possible unlock prompt); CI has none.
    /// Run with `cargo test -p nexus-xbox -- --ignored keyring`.
    #[test]
    #[ignore = "requires an OS keychain"]
    fn keyring_store_round_trip() {
        let store =
            KeyringTokenStore::with_service(&format!("xcloud-rs-test-{}", uuid::Uuid::new_v4()));
        store.clear_all().unwrap();

        assert_eq!(store.load_msa_token().unwrap(), "");
        assert_eq!(store.load_refresh_token().unwrap(), "");
        assert!(!store.has_session().unwrap());
        assert!(!store.lpt_token_is_fresh().unwrap());
        assert_eq!(store.load_stream_tokens().unwrap(), StreamTokens::default());

        store.save_msa_token("MSA").unwrap();
        store.save_refresh_token("REFRESH").unwrap();
        store
            .save_lpt_token("LPT", Some(Utc::now() + Duration::hours(1)))
            .unwrap();
        store.save_stream_tokens(&sample_tokens()).unwrap();

        assert_eq!(store.load_msa_token().unwrap(), "MSA");
        assert_eq!(store.load_refresh_token().unwrap(), "REFRESH");
        assert!(store.has_session().unwrap());
        assert_eq!(store.load_lpt_token().unwrap(), "LPT");
        assert!(store.lpt_token_is_fresh().unwrap());
        assert_eq!(store.load_stream_tokens().unwrap(), sample_tokens());

        store
            .save_lpt_token("LPT", Some(Utc::now() - Duration::seconds(1)))
            .unwrap();
        assert!(!store.lpt_token_is_fresh().unwrap());
        store.save_lpt_token("LPT", None).unwrap();
        assert!(!store.lpt_token_is_fresh().unwrap());

        // Real tokens outgrow one Windows Credential Manager item (2560 bytes).
        let large = "T".repeat(6000);
        store.save_refresh_token(&large).unwrap();
        let restarted = KeyringTokenStore::with_service(store.service());
        assert_eq!(restarted.load_refresh_token().unwrap(), large);
        assert_eq!(restarted.load_stream_tokens().unwrap(), sample_tokens());

        // Saving an empty value removes the entry.
        store.save_refresh_token("").unwrap();
        assert!(!store.has_session().unwrap());

        store.clear_all().unwrap();
        assert_eq!(store.load_msa_token().unwrap(), "");
        assert_eq!(store.load_lpt_token().unwrap(), "");
        assert_eq!(store.load_stream_tokens().unwrap(), StreamTokens::default());
        // Clearing twice is fine.
        store.clear_all().unwrap();
    }
}
