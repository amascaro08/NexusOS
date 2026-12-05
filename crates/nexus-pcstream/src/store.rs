// NexusOS — GPL-3.0-only.
//! Separate private PC identity/host records. No Microsoft/reporting credentials,
//! environment discovery, raw error logging or silent credential reset.
use crate::identity::Identity;
use openssl::{pkey::PKey, x509::X509};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    net::IpAddr,
    path::Path,
};
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("PC settings must be owned by this user, private and ordinary files")]
    Unsafe,
    #[error("Cannot read or write private PC settings")]
    Io,
    #[error("PC settings are malformed; existing files were preserved")]
    Invalid,
    #[error("Saved PC hosts belong to another client identity; restore it or explicitly re-pair")]
    IdentityMismatch,
    #[error("The saved PC host limit has been reached")]
    Full,
}
type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            height: 1080,
            fps: 60,
            bitrate_kbps: 20000,
        }
    }
}
impl Preferences {
    pub fn valid(self) -> bool {
        [720, 1080].contains(&self.height)
            && [30, 60].contains(&self.fps)
            && (1000..=50000).contains(&self.bitrate_kbps)
    }
    pub fn width(self) -> u32 {
        if self.height == 720 { 1280 } else { 1920 }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Host {
    pub id: String,
    pub name: String,
    pub address: IpAddr,
    pub http_port: u16,
    pub https_port: u16,
    pub server_id: Option<String>,
    pub certificate_pem: String,
    pub preferences: Preferences,
}
impl Host {
    pub fn valid(&self) -> bool {
        self.id.len() == 32
            && self
                .id
                .bytes()
                .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
            && !self.name.trim().is_empty()
            && self.name.len() <= 160
            && !self.name.chars().any(char::is_control)
            && !self.address.is_multicast()
            && !self.address.is_unspecified()
            && self.http_port > 0
            && self.https_port > 0
            && self.server_id.as_ref().is_none_or(|id| {
                !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control)
            })
            && self.certificate_pem.len() <= 16384
            && X509::from_pem(self.certificate_pem.as_bytes()).is_ok()
            && self.preferences.valid()
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredIdentity {
    version: u32,
    client_id: String,
    certificate_pem: String,
    private_key_pem: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredHosts {
    version: u32,
    identity: String,
    hosts: Vec<Host>,
}
#[cfg(unix)]
fn metadata_private(meta: &fs::Metadata, directory: bool) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // SAFETY: geteuid has no arguments or side effects; it identifies this process.
    let owner = unsafe { libc::geteuid() };
    meta.uid() == owner
        && meta.permissions().mode() & 0o077 == 0
        && if directory {
            meta.is_dir() && !meta.file_type().is_symlink()
        } else {
            meta.is_file() && meta.nlink() == 1
        }
}
#[cfg(not(unix))]
fn metadata_private(_: &fs::Metadata, _: bool) -> bool {
    false
}
fn directory(root: &Path) -> Result<()> {
    if !root.try_exists().map_err(|_| Error::Io)? {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(root).map_err(|_| Error::Io)?;
    }
    if !metadata_private(&fs::symlink_metadata(root).map_err(|_| Error::Io)?, true) {
        return Err(Error::Unsafe);
    }
    Ok(())
}
fn read(root: &Path, name: &str, maximum: usize) -> Result<Option<Vec<u8>>> {
    directory(root)?;
    let path = root.join(name);
    let initial = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::Io),
    };
    if !metadata_private(&initial, false) || initial.file_type().is_symlink() {
        return Err(Error::Unsafe);
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| Error::Io)?;
    let meta = file.metadata().map_err(|_| Error::Io)?;
    if !metadata_private(&meta, false) || meta.len() > maximum as u64 {
        return Err(Error::Unsafe);
    }
    let mut bytes = Vec::new();
    file.take(maximum as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Io)?;
    if bytes.len() > maximum {
        return Err(Error::Invalid);
    }
    Ok(Some(bytes))
}
fn write(root: &Path, name: &str, bytes: &[u8], new: bool) -> Result<bool> {
    directory(root)?;
    if bytes.len() > 1024 * 1024 {
        return Err(Error::Invalid);
    }
    let path = root.join(name);
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !metadata_private(&meta, false) || meta.file_type().is_symlink() {
            return Err(Error::Unsafe);
        }
        if new {
            return Ok(false);
        }
    }
    let mut temporary = tempfile::Builder::new()
        .prefix(".pc-")
        .tempfile_in(root)
        .map_err(|_| Error::Io)?;
    temporary.write_all(bytes).map_err(|_| Error::Io)?;
    temporary.as_file().sync_all().map_err(|_| Error::Io)?;
    if new {
        match temporary.persist_noclobber(&path) {
            Ok(_) => {}
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Ok(false);
            }
            Err(_) => return Err(Error::Io),
        }
    } else {
        temporary.persist(&path).map_err(|_| Error::Io)?;
    }
    fs::File::open(root)
        .and_then(|file| file.sync_all())
        .map_err(|_| Error::Io)?;
    Ok(true)
}
pub fn identity(root: &Path) -> Result<Identity> {
    let mut bytes = read(root, "identity.json", 64 * 1024)?;
    if bytes.is_none() {
        let identity = Identity::generate().map_err(|_| Error::Invalid)?;
        let stored = StoredIdentity {
            version: 1,
            client_id: identity.client_id.clone(),
            certificate_pem: String::from_utf8(
                identity.certificate_pem().map_err(|_| Error::Invalid)?,
            )
            .map_err(|_| Error::Invalid)?,
            private_key_pem: String::from_utf8(
                identity
                    .key
                    .private_key_to_pem_pkcs8()
                    .map_err(|_| Error::Invalid)?,
            )
            .map_err(|_| Error::Invalid)?,
        };
        let encoded = serde_json::to_vec(&stored).map_err(|_| Error::Invalid)?;
        if write(root, "identity.json", &encoded, true)? {
            return Ok(identity);
        }
        bytes = read(root, "identity.json", 64 * 1024)?;
    }
    let stored: StoredIdentity =
        serde_json::from_slice(&bytes.ok_or(Error::Io)?).map_err(|_| Error::Invalid)?;
    if stored.version != 1
        || stored.client_id.len() != 16
        || !stored.client_id.bytes().all(|b| b.is_ascii_hexdigit())
        || stored.certificate_pem.len() > 16384
        || stored.private_key_pem.len() > 16384
    {
        return Err(Error::Invalid);
    }
    let key = PKey::private_key_from_pem(stored.private_key_pem.as_bytes())
        .map_err(|_| Error::Invalid)?;
    let certificate =
        X509::from_pem(stored.certificate_pem.as_bytes()).map_err(|_| Error::Invalid)?;
    if !certificate
        .public_key()
        .map_err(|_| Error::Invalid)?
        .public_eq(&key)
    {
        return Err(Error::Invalid);
    }
    Ok(Identity {
        key,
        certificate,
        client_id: stored.client_id,
    })
}
fn identity_id(identity: &Identity) -> Result<String> {
    Ok(crate::identity::hex(
        &identity
            .certificate
            .digest(openssl::hash::MessageDigest::sha256())
            .map_err(|_| Error::Invalid)?,
    ))
}
pub fn hosts(root: &Path, identity: &Identity) -> Result<Vec<Host>> {
    let Some(bytes) = read(root, "hosts.json", 1024 * 1024)? else {
        return Ok(Vec::new());
    };
    let stored: StoredHosts = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
    if stored.version != 1 || stored.hosts.len() > 16 {
        return Err(Error::Invalid);
    }
    if stored.identity != identity_id(identity)? {
        return Err(Error::IdentityMismatch);
    }
    let mut ids = std::collections::HashSet::new();
    if stored
        .hosts
        .iter()
        .any(|host| !host.valid() || !ids.insert(host.id.as_str()))
    {
        return Err(Error::Invalid);
    }
    Ok(stored.hosts)
}
pub fn save_hosts(root: &Path, identity: &Identity, hosts: &[Host]) -> Result<()> {
    if hosts.len() > 16 {
        return Err(Error::Full);
    }
    let mut ids = std::collections::HashSet::new();
    if hosts
        .iter()
        .any(|host| !host.valid() || !ids.insert(host.id.as_str()))
    {
        return Err(Error::Invalid);
    }
    let stored = StoredHosts {
        version: 1,
        identity: identity_id(identity)?,
        hosts: hosts.to_vec(),
    };
    write(
        root,
        "hosts.json",
        &serde_json::to_vec(&stored).map_err(|_| Error::Invalid)?,
        false,
    )?;
    Ok(())
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn private_identity_is_reused_and_host_trust_is_bound_to_it() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("pc");
        let first = identity(&root).unwrap();
        let second = identity(&root).unwrap();
        assert_eq!(first.client_id(), second.client_id());
        assert_eq!(
            first.certificate_pem().unwrap(),
            second.certificate_pem().unwrap()
        );
        let host = Host {
            id: uuid::Uuid::new_v4().simple().to_string(),
            name: "My PC".into(),
            address: "192.168.1.20".parse().unwrap(),
            http_port: 47989,
            https_port: 47984,
            server_id: None,
            certificate_pem: String::from_utf8(first.certificate_pem().unwrap()).unwrap(),
            preferences: Preferences::default(),
        };
        save_hosts(&root, &first, &[host]).unwrap();
        assert_eq!(hosts(&root, &second).unwrap().len(), 1);
        let other = Identity::generate().unwrap();
        assert!(matches!(hosts(&root, &other), Err(Error::IdentityMismatch)));
        save_hosts(&root, &first, &[]).unwrap();
        assert!(hosts(&root, &first).unwrap().is_empty());
        assert_eq!(identity(&root).unwrap().client_id(), first.client_id());
    }
    #[test]
    fn symlinks_insecure_permissions_and_corrupt_files_are_preserved_not_followed_or_reset() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("pc");
        let id = identity(&root).unwrap();
        let path = root.join("identity.json");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(identity(&root), Err(Error::Unsafe)));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(&path, b"broken").unwrap();
        assert!(matches!(identity(&root), Err(Error::Invalid)));
        assert_eq!(fs::read(&path).unwrap(), b"broken");
        fs::remove_file(&path).unwrap();
        let outside = directory.path().join("outside");
        fs::write(&outside, b"secret").unwrap();
        symlink(&outside, &path).unwrap();
        assert!(identity(&root).is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"secret");
        let host_path = root.join("hosts.json");
        symlink(&outside, &host_path).unwrap();
        assert!(save_hosts(&root, &id, &[]).is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"secret");
    }
}
