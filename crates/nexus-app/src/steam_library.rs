// NexusOS — GPL-3.0-only.
//! Read-only installed Steam discovery. Steam remains responsible for licences,
//! compatibility, downloads and execution; no executable or launch arguments are read.
use nexus_proto::models::LibraryCard;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const MAX_BYTES: usize = 1024 * 1024;
const MAX_GAMES: usize = 512;
const MAX_LIBRARIES: usize = 32;
#[derive(Debug, Clone)]
pub struct Installed {
    pub app_id: u32,
    pub card: LibraryCard,
    pub manifest: PathBuf,
    pub update_required: bool,
}
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub games: Vec<Installed>,
    pub libraries: usize,
    pub skipped: usize,
    pub truncated: bool,
}
#[derive(Debug)]
enum Value {
    Text(String),
    Object(BTreeMap<String, Value>),
}
impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }
    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}
#[derive(Debug)]
enum Token {
    Open,
    Close,
    Text(String),
}
fn parse(text: &str) -> Option<Value> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let bytes = text.strip_prefix('\u{feff}').unwrap_or(text).as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if tokens.len() >= 32768 {
            return None;
        }
        match bytes[at] {
            c if c.is_ascii_whitespace() => at += 1,
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
            }
            b'{' => {
                tokens.push(Token::Open);
                at += 1;
            }
            b'}' => {
                tokens.push(Token::Close);
                at += 1;
            }
            b'"' => {
                at += 1;
                let mut value = Vec::new();
                let mut closed = false;
                while at < bytes.len() {
                    let c = bytes[at];
                    at += 1;
                    if c == b'"' {
                        closed = true;
                        break;
                    }
                    if c == b'\\' {
                        let next = *bytes.get(at)?;
                        at += 1;
                        match next {
                            b'"' | b'\\' => value.push(next),
                            _ => {
                                value.push(c);
                                value.push(next);
                            }
                        }
                    } else {
                        value.push(c);
                    }
                    if value.len() > 16384 {
                        return None;
                    }
                }
                if !closed {
                    return None;
                }
                tokens.push(Token::Text(String::from_utf8(value).ok()?));
            }
            _ => {
                let start = at;
                while at < bytes.len()
                    && !bytes[at].is_ascii_whitespace()
                    && !b"{}\"".contains(&bytes[at])
                {
                    at += 1;
                }
                if start == at || at - start > 16384 {
                    return None;
                }
                tokens.push(Token::Text(
                    std::str::from_utf8(&bytes[start..at]).ok()?.to_owned(),
                ));
            }
        }
    }
    fn object(tokens: &mut std::vec::IntoIter<Token>, depth: usize) -> Option<Value> {
        if depth > 12 {
            return None;
        }
        let mut map = BTreeMap::new();
        loop {
            let key = match tokens.next() {
                Some(Token::Text(key)) => key.to_ascii_lowercase(),
                Some(Token::Close) if depth > 0 => return Some(Value::Object(map)),
                None if depth == 0 => return Some(Value::Object(map)),
                _ => return None,
            };
            if map.len() >= 2048 || map.contains_key(&key) {
                return None;
            }
            let value = match tokens.next()? {
                Token::Text(value) => Value::Text(value),
                Token::Open => object(tokens, depth + 1)?,
                Token::Close => return None,
            };
            map.insert(key, value);
        }
    }
    let mut tokens = tokens.into_iter();
    let value = object(&mut tokens, 0)?;
    tokens.next().is_none().then_some(value)
}
fn read_budget(path: &Path, budget: &mut usize) -> Option<Value> {
    let meta = fs::symlink_metadata(path).ok()?;
    let limit = MAX_BYTES.min(*budget);
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > MAX_BYTES as u64 {
        return None;
    }
    if meta.len() > limit as u64 {
        *budget = 0;
        return None;
    }
    let mut bytes = Vec::new();
    let read = fs::File::open(path)
        .ok()?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes);
    let consumed = bytes.len();
    if consumed > *budget {
        *budget = 0;
        return None;
    }
    *budget -= consumed;
    read.ok()?;
    let text = String::from_utf8(bytes).ok()?;
    parse(&text)
}
fn library_paths(value: &Value) -> Vec<PathBuf> {
    let Some(Value::Object(folders)) = value.get("libraryfolders") else {
        return Vec::new();
    };
    folders
        .iter()
        .filter(|(key, _)| !key.is_empty() && key.bytes().all(|c| c.is_ascii_digit()))
        .filter_map(|(_, value)| {
            let path = value
                .text()
                .or_else(|| value.get("path").and_then(Value::text))?;
            if path.len() > 4096 || path.chars().any(char::is_control) {
                return None;
            }
            let path = PathBuf::from(path);
            path.is_absolute().then_some(path)
        })
        .take(MAX_LIBRARIES + 1)
        .collect()
}
fn manifest(path: &Path) -> Option<Installed> {
    let mut budget = MAX_BYTES;
    manifest_budget(path, &mut budget)
}
fn manifest_budget(path: &Path, budget: &mut usize) -> Option<Installed> {
    let value = read_budget(path, budget)?;
    let state = value.get("appstate")?;
    let text = |key: &str| state.get(key)?.text();
    let app_id: u32 = text("appid")?.parse().ok()?;
    if app_id == 0 || path.file_name()?.to_str()? != format!("appmanifest_{app_id}.acf") {
        return None;
    }
    let flags: u64 = text("stateflags")?.parse().ok()?;
    if flags & 4 == 0 {
        return None;
    } // Steam's FullyInstalled bit; not an entitlement claim.
    let name: String = text("name")?
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect();
    if name.trim().is_empty() {
        return None;
    }
    let install = Path::new(text("installdir")?);
    if install.components().count() != 1
        || !matches!(install.components().next(), Some(Component::Normal(_)))
    {
        return None;
    }
    if !path.parent()?.join("common").join(install).is_dir() {
        return None;
    }
    Some(Installed {
        app_id, manifest: path.to_owned(), update_required: flags & 2 != 0,
        card: LibraryCard { title_id: format!("steam:{app_id}"), name,
            description: "Installed Steam game. Steam checks ownership, compatibility and updates. Launch requests do not establish actual play time.".into(),
            art_url: format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/library_600x900.jpg"),
            ..Default::default() },
    })
}
pub fn runtime_hint(game: &Installed) -> bool {
    let name = game.card.name.as_str();
    name == "Proton Experimental"
        || name.starts_with("Steam Linux Runtime")
        || name == "Steamworks Common Redistributables"
        || name
            .strip_prefix("Proton ")
            .is_some_and(|version| version.starts_with(|c: char| c.is_ascii_digit()))
}

/// Conventional native and user-Flatpak roots plus the libraries Steam itself records.
/// No recursive home scan, process enumeration, account file or credentials are read.
pub fn scan(home: &Path) -> Catalog {
    let mut result = Catalog::default();
    let mut roots = BTreeSet::new();
    let mut pending: Vec<PathBuf> = [
        ".local/share/Steam",
        ".steam/steam",
        ".steam/root",
        ".var/app/com.valvesoftware.Steam/data/Steam",
    ]
    .into_iter()
    .map(|p| home.join(p))
    .collect();
    let mut games = BTreeMap::new();
    let mut budget = 32 * 1024 * 1024;
    let mut visited_entries = 0;
    'libraries: while let Some(candidate) = pending.pop() {
        let Ok(root) = candidate.canonicalize() else {
            continue;
        };
        if !root.join("steamapps").is_dir() || roots.contains(&root) {
            continue;
        }
        if roots.len() == MAX_LIBRARIES {
            result.truncated = true;
            break;
        }
        roots.insert(root.clone());
        for file in [
            root.join("steamapps/libraryfolders.vdf"),
            root.join("config/libraryfolders.vdf"),
        ] {
            if budget == 0 {
                result.truncated = true;
                break 'libraries;
            }
            if let Some(value) = read_budget(&file, &mut budget) {
                for path in library_paths(&value) {
                    if pending.len() < 128 {
                        pending.push(path);
                    } else {
                        result.truncated = true;
                    }
                }
            }
        }
        let Ok(entries) = fs::read_dir(root.join("steamapps")) else {
            result.skipped += 1;
            continue;
        };
        for entry in entries {
            if visited_entries >= 4096 || budget == 0 {
                result.truncated = true;
                break 'libraries;
            }
            visited_entries += 1;
            let Ok(entry) = entry else {
                result.skipped += 1;
                continue;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let Some(game) = manifest_budget(&entry.path(), &mut budget) else {
                result.skipped += 1;
                continue;
            };
            if games.len() == MAX_GAMES && !games.contains_key(&game.app_id) {
                result.truncated = true;
                break;
            }
            games.entry(game.app_id).or_insert(game);
        }
    }
    result.libraries = roots.len();
    result.games = games.into_values().collect();
    result
        .games
        .sort_by_cached_key(|game| (game.card.name.to_lowercase(), game.app_id));
    result
}
pub fn app_id(id: &str) -> Option<u32> {
    let number = id.strip_prefix("steam:")?;
    let value: u32 = number.parse().ok()?;
    (value > 0 && id == format!("steam:{value}")).then_some(value)
}
/// Revalidate a previously discovered selection immediately before handing its ID to Steam.
pub fn validate(game: &Installed) -> bool {
    manifest(&game.manifest).is_some_and(|current| current.app_id == game.app_id)
}

#[derive(Debug, Clone)]
pub enum Launcher {
    Native(PathBuf),
    Flatpak(PathBuf),
}
pub fn launcher(home: &Path) -> Option<Launcher> {
    if !crate::local_game::available() {
        return None;
    }
    if let Some(path) = nexus_platform::which("steam") {
        return Some(Launcher::Native(path));
    }
    home.join(".var/app/com.valvesoftware.Steam/data/Steam")
        .is_dir()
        .then(|| nexus_platform::which("flatpak"))
        .flatten()
        .map(Launcher::Flatpak)
}
pub fn launch(game: &Installed, launcher: &Launcher) -> Result<std::process::Child, String> {
    if !validate(game) {
        return Err(
            "Steam's installation changed or its library is unavailable. Refresh installed apps."
                .into(),
        );
    }
    let uri = format!("steam://rungameid/{}", game.app_id);
    let mut command = match launcher {
        Launcher::Native(program) => std::process::Command::new(program),
        Launcher::Flatpak(program) => {
            let mut command = std::process::Command::new(program);
            command.args(["run", "com.valvesoftware.Steam"]);
            command
        }
    };
    command
        .arg(uri)
        .env_remove("SteamAppId")
        .env_remove("SteamGameId")
        .env_remove("SteamClientLaunch")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| {
            "Could not start the installed Steam runtime. Open Steam to check its setup.".into()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn install(root: &Path, id: u32, name: &str, flags: u64) -> PathBuf {
        let apps = root.join("steamapps");
        fs::create_dir_all(apps.join("common/Game")).unwrap();
        let path = apps.join(format!("appmanifest_{id}.acf"));
        fs::write(&path, format!(r#""AppState" {{ "appid" "{id}" "name" "{name}" "StateFlags" "{flags}" "installdir" "Game" }}"#)).unwrap();
        path
    }
    #[test]
    fn malformed_reads_still_consume_the_shared_scan_budget() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.acf");
        fs::write(&path, [0xff; 64]).unwrap();
        let mut budget = 100;
        assert!(read_budget(&path, &mut budget).is_none());
        assert_eq!(budget, 36);
        assert!(read_budget(&path, &mut budget).is_none());
        assert_eq!(budget, 0);
    }
    #[test]
    fn discovers_default_modern_and_legacy_libraries_without_reading_account_files() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = home.join(".local/share/Steam");
        install(&root, 10, "Native game", 4);
        let external = home.join("SD library with spaces");
        install(&external, 20, "SD game", 6);
        fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            format!(
                r#""libraryfolders" {{ "0" {{ "path" "{}" }} "1" "{}" }}"#,
                root.display(),
                external.display()
            ),
        )
        .unwrap();
        let catalog = scan(home);
        assert_eq!(catalog.libraries, 2);
        assert_eq!(catalog.games.len(), 2);
        assert!(
            catalog
                .games
                .iter()
                .any(|g| g.app_id == 20 && g.update_required)
        );
        assert!(catalog.games.iter().all(validate));
        assert_eq!(catalog.games[0].card.title_id, "steam:10");
        assert!(!home.join(".local/share/Steam/userdata").exists());
    }
    #[test]
    fn cyclic_or_duplicate_library_paths_do_not_duplicate_games() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(".local/share/Steam");
        install(&root, 10, "Game", 4);
        fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            format!(
                r#""libraryfolders" {{ "0" "{}" "1" "{}" }}"#,
                root.display(),
                root.display()
            ),
        )
        .unwrap();
        let catalog = scan(dir.path());
        assert_eq!(catalog.libraries, 1);
        assert_eq!(catalog.games.len(), 1);
    }
    #[test]
    fn missing_incomplete_or_mismatched_manifests_never_become_launchable_games() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(".local/share/Steam");
        let path = install(&root, 10, "Game", 4);
        let selected = manifest(&path).unwrap();
        fs::remove_dir_all(root.join("steamapps/common/Game")).unwrap();
        assert!(!validate(&selected));
        install(&root, 10, "Game", 2);
        assert!(scan(dir.path()).games.is_empty());
        let path = install(&root, 10, "Game", 4);
        fs::rename(path, root.join("steamapps/appmanifest_11.acf")).unwrap();
        assert!(scan(dir.path()).games.is_empty());
    }
    #[test]
    fn path_traversal_and_duplicate_manifest_keys_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(".local/share/Steam");
        let path = install(&root, 10, "Game", 4);
        for folder in ["..", ".", "/tmp", "../Game", "Game/Sub"] {
            fs::write(&path, format!(r#""AppState" {{ "appid" "10" "name" "Game" "StateFlags" "4" "installdir" "{folder}" }}"#)).unwrap();
            assert!(manifest(&path).is_none());
        }
        assert!(parse(r#""AppState" { "appid" "10" "AppID" "20" }"#).is_none());
    }
    #[test]
    fn quoted_braces_comments_unicode_and_escapes_are_supported_but_malformed_input_is_not() {
        let value =
            parse("// comment\n\"AppState\" { \"name\" \"Café {game} \\\"quoted\\\"\" }").unwrap();
        assert_eq!(
            value.get("appstate").unwrap().get("name").unwrap().text(),
            Some("Café {game} \"quoted\"")
        );
        for text in ["\"unclosed", "a { b c", "a b }", "a", "{"] {
            assert!(parse(text).is_none(), "{text}");
        }
        assert!(parse(&" ".repeat(MAX_BYTES + 1)).is_none());
        assert!(parse(&format!("{}x y{}", "a {".repeat(14), "}".repeat(14))).is_none());
    }
    #[cfg(unix)]
    #[test]
    fn root_symlinks_are_deduplicated_but_linked_manifests_are_not_followed() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(".local/share/Steam");
        let path = install(&root, 10, "Game", 4);
        fs::create_dir_all(dir.path().join(".steam")).unwrap();
        symlink(&root, dir.path().join(".steam/root")).unwrap();
        assert_eq!(scan(dir.path()).games.len(), 1);
        fs::rename(&path, root.join("saved.acf")).unwrap();
        symlink(root.join("saved.acf"), &path).unwrap();
        assert!(scan(dir.path()).games.is_empty());
    }
    #[test]
    fn ids_are_a_separate_canonical_namespace_never_shell_commands_or_xbox_ids() {
        assert_eq!(app_id("steam:730"), Some(730));
        for text in [
            "730",
            "T123",
            "steam:0",
            "steam:0001",
            "steam:1;sh",
            "steam:../1",
            "steam:4294967296",
            "steam:-1",
        ] {
            assert!(app_id(text).is_none());
        }
    }
    #[test]
    fn a_catalog_never_exceeds_its_game_budget() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(".local/share/Steam");
        for id in 1..=MAX_GAMES + 1 {
            install(&root, id as u32, "Game", 4);
        }
        let catalog = scan(dir.path());
        assert_eq!(catalog.games.len(), MAX_GAMES);
        assert!(catalog.truncated);
    }
}
