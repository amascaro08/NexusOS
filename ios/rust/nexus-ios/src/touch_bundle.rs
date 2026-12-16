//! Microsoft's official touch layouts ("touch adaptation bundles").
//!
//! A game that supports touch lists one or more bundles; each is a zip with a
//! `takxmanifest.json`, the layouts (JSON, one folder per language), the pictures the
//! layouts draw on their buttons, and an optional `context.json` whose `state` the
//! game changes while it runs (`patchstate`). Layouts point into their own
//! `definitions` and into that state with `$ref`, so before the app can draw one every
//! reference is replaced by what it points at.
//!
//! This file only reads bytes and JSON; downloading and caching live in `xbox.rs`.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// A bundle bigger than this is refused (they are a few hundred KB in practice).
pub const MAX_BUNDLE_BYTES: usize = 32 * 1024 * 1024;
/// Total unpacked size, and the most files, a bundle may hold.
const MAX_UNPACKED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FILES: usize = 4000;
/// How deep references may chain before we give up on a layout.
const MAX_REF_DEPTH: usize = 24;

// ---------------------------------------------------------------------------- zip

/// One file out of a zip: its path inside the zip and its bytes.
pub struct ZipFile {
    pub name: String,
    pub data: Vec<u8>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Reads every file of a zip archive (stored or deflated; no zip64, no encryption).
pub fn unzip(bytes: &[u8]) -> Result<Vec<ZipFile>, String> {
    // The end-of-central-directory record sits in the last 64 KB + 22 bytes.
    let search_from = bytes.len().saturating_sub(65_557);
    let eocd = (search_from..bytes.len().saturating_sub(21))
        .rev()
        .find(|&i| u32_at(bytes, i) == Some(0x0605_4b50))
        .ok_or("not a zip file")?;
    let count = u16_at(bytes, eocd + 10).ok_or("bad zip")? as usize;
    let mut at = u32_at(bytes, eocd + 16).ok_or("bad zip")? as usize;
    if count > MAX_FILES {
        return Err(format!("zip lists {count} files"));
    }
    let mut files = Vec::with_capacity(count);
    let mut total: u64 = 0;
    for _ in 0..count {
        if u32_at(bytes, at) != Some(0x0201_4b50) {
            return Err("bad zip directory".into());
        }
        let flags = u16_at(bytes, at + 8).ok_or("bad zip")?;
        let method = u16_at(bytes, at + 10).ok_or("bad zip")?;
        let packed = u32_at(bytes, at + 20).ok_or("bad zip")? as usize;
        let size = u32_at(bytes, at + 24).ok_or("bad zip")? as u64;
        let name_len = u16_at(bytes, at + 28).ok_or("bad zip")? as usize;
        let extra_len = u16_at(bytes, at + 30).ok_or("bad zip")? as usize;
        let comment_len = u16_at(bytes, at + 32).ok_or("bad zip")? as usize;
        let local = u32_at(bytes, at + 42).ok_or("bad zip")? as usize;
        let name_bytes = bytes.get(at + 46..at + 46 + name_len).ok_or("bad zip")?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        at += 46 + name_len + extra_len + comment_len;
        if name.ends_with('/') {
            continue;
        }
        if flags & 1 != 0 {
            return Err(format!("{name} is encrypted"));
        }
        if packed == 0xFFFF_FFFF || size == 0xFFFF_FFFF {
            return Err("zip64 isn't supported".into());
        }
        total += size;
        if total > MAX_UNPACKED_BYTES {
            return Err("bundle unpacks too big".into());
        }
        if u32_at(bytes, local) != Some(0x0403_4b50) {
            return Err(format!("bad zip entry for {name}"));
        }
        let start = local
            + 30
            + u16_at(bytes, local + 26).ok_or("bad zip")? as usize
            + u16_at(bytes, local + 28).ok_or("bad zip")? as usize;
        let raw = bytes
            .get(start..start + packed)
            .ok_or_else(|| format!("{name} is cut short"))?;
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let mut out = Vec::with_capacity(size as usize);
                flate2::read::DeflateDecoder::new(raw)
                    .take(size + 1)
                    .read_to_end(&mut out)
                    .map_err(|e| format!("{name}: {e}"))?;
                out
            }
            other => return Err(format!("{name} uses compression {other}")),
        };
        if data.len() as u64 != size {
            return Err(format!("{name} has the wrong size"));
        }
        files.push(ZipFile { name, data });
    }
    Ok(files)
}

/// A path inside a bundle as a safe relative path (no `..`, no absolute paths).
pub fn safe_relative(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

// ---------------------------------------------------------------------------- bundle

/// A bundle read from its unpacked folder.
#[derive(Debug, Clone)]
pub struct Bundle {
    pub version: String,
    pub version_name: String,
    pub default_layout: String,
    /// Layout name → the layout as written (references not yet resolved).
    pub layouts: Vec<(String, Value)>,
    /// `context.json`, whose `state` the game patches.
    pub context: Value,
    /// Picture name (lowercased, no extension) → file.
    pub assets: HashMap<String, PathBuf>,
}

/// All files under `dir`, as paths relative to it.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(dir.join(&rel)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = rel.join(entry.file_name());
            match entry.file_type() {
                Ok(t) if t.is_dir() => stack.push(path),
                Ok(t) if t.is_file() => out.push(path),
                _ => {}
            }
        }
    }
    out.sort();
    out
}

/// Path components, lowercased, for case-insensitive matching.
fn parts(path: &Path) -> Vec<String> {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

/// A folder named in the manifest (`"./Layouts/"`) as lowercased parts.
fn folder_parts(value: Option<&Value>, fallback: &str) -> Vec<String> {
    let text = match value {
        Some(Value::String(s)) => s.as_str(),
        Some(Value::Object(o)) => o
            .get("path")
            .or_else(|| o.get("folder"))
            .and_then(Value::as_str)
            .unwrap_or(fallback),
        _ => fallback,
    };
    safe_relative(text).map_or_else(Vec::new, |p| parts(&p))
}

/// The folders to look in for a locale such as `en-GB`: `en-gb`, `en`, `neutral`.
pub fn locale_folders(locale: &str) -> Vec<String> {
    let id = locale.to_lowercase().replace('_', "-");
    let mut out = vec![id.clone()];
    if let Some((language, _)) = id.split_once('-') {
        out.push(language.to_owned());
    }
    out.push("neutral".into());
    out.dedup();
    out
}

/// Reads an unpacked bundle. Layouts and pictures come from the first of the locale
/// folders that has them; a layout found in no locale folder is still used.
pub fn read_bundle(dir: &Path, locale: &str) -> Result<Bundle, String> {
    let files = files_under(dir);
    let find = |wanted: &[String]| {
        files
            .iter()
            .find(|f| parts(f) == wanted)
            .map(|f| dir.join(f))
    };
    let manifest_path = find(&["takxmanifest.json".into()]).ok_or("no takxmanifest.json")?;
    let manifest: Value = read_json(&manifest_path)?;
    let text = |key: &str| {
        manifest
            .get(key)
            .map(|v| match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            })
            .unwrap_or_default()
    };
    let locales = locale_folders(locale);
    let rank = |folder: &str| {
        locales
            .iter()
            .position(|l| l == folder)
            .unwrap_or(locales.len())
    };

    let layouts_dir = folder_parts(manifest.get("layouts"), "layouts");
    let mut best: HashMap<String, (usize, PathBuf)> = HashMap::new();
    for file in &files {
        let p = parts(file);
        if p.len() < layouts_dir.len() + 1 || p[..layouts_dir.len()] != layouts_dir[..] {
            continue;
        }
        let rest = &p[layouts_dir.len()..];
        let Some(name) = rest.last().and_then(|n| n.strip_suffix(".json")) else {
            continue;
        };
        let score = if rest.len() > 1 {
            rank(&rest[0])
        } else {
            locales.len()
        };
        let entry = best
            .entry(name.to_owned())
            .or_insert((usize::MAX, PathBuf::new()));
        if score < entry.0 || (score == entry.0 && entry.1.as_os_str().is_empty()) {
            *entry = (score, file.clone());
        }
    }
    let mut layouts = Vec::new();
    let mut names: Vec<_> = best.into_iter().collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, (_, file)) in names {
        let name = file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        match read_json(&dir.join(&file)) {
            Ok(layout) => layouts.push((name, layout)),
            Err(e) => tracing::warn!(target: crate::LOG, "touch bundle layout {name}: {e}"),
        }
    }
    if layouts.is_empty() {
        return Err("no layouts in the bundle".into());
    }

    let context_parts = folder_parts(manifest.get("context"), "context.json");
    let context = find(&context_parts)
        .map(|p| read_json(&p))
        .transpose()?
        .unwrap_or_else(|| serde_json::json!({ "state": {} }));

    let assets_dir = folder_parts(manifest.get("assets"), "assets");
    let mut assets: HashMap<String, (usize, u32, PathBuf)> = HashMap::new();
    for file in &files {
        let p = parts(file);
        if p.len() < assets_dir.len() + 1 || p[..assets_dir.len()] != assets_dir[..] {
            continue;
        }
        let rest = &p[assets_dir.len()..];
        let Some(file_name) = rest.last() else {
            continue;
        };
        let Some((stem, ext)) = file_name.rsplit_once('.') else {
            continue;
        };
        if !matches!(ext, "png" | "jpg" | "jpeg" | "pdf" | "svg") {
            continue;
        }
        let score = if rest.len() > 1 {
            rank(&rest[0])
        } else {
            locales.len()
        };
        // `@3x` folders (or `name@3x.png`) are the sharpest; prefer the largest.
        let scale = rest
            .iter()
            .chain(std::iter::once(&stem.to_owned()))
            .find_map(|s| {
                let (_, n) = s.rsplit_once('@')?;
                n.strip_suffix('x')?.parse::<u32>().ok()
            })
            .unwrap_or(1);
        let key = stem.split('@').next().unwrap_or(stem).to_owned();
        let better = assets
            .get(&key)
            .is_none_or(|(s, sc, _)| score < *s || (score == *s && scale > *sc));
        if better {
            assets.insert(key, (score, scale, dir.join(file)));
        }
    }
    let mut default_layout = text("defaultLayout");
    if default_layout.is_empty() {
        default_layout = layouts[0].0.clone();
    }
    Ok(Bundle {
        version: text("version"),
        version_name: text("versionName"),
        default_layout,
        layouts,
        context,
        assets: assets.into_iter().map(|(k, (_, _, p))| (k, p)).collect(),
    })
}

fn read_json(path: &Path) -> Result<Value, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    // Some tools write a byte-order mark.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice(bytes).map_err(|e| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        format!("{name}: {e}")
    })
}

impl Bundle {
    /// Every layout with its references filled in and asset pictures given a `path`.
    pub fn resolved(&self) -> Map<String, Value> {
        let mut out = Map::new();
        for (name, layout) in &self.layouts {
            let mut value = resolve(layout, layout, &self.context, 0);
            if let Value::Object(o) = &mut value {
                o.remove("definitions");
            }
            self.attach_assets(&mut value);
            out.insert(name.clone(), value);
        }
        out
    }

    /// Gives each `{"type":"asset","value":"name"}` the picture's file path.
    fn attach_assets(&self, value: &mut Value) {
        match value {
            Value::Object(o) => {
                if o.get("type").and_then(Value::as_str) == Some("asset")
                    && let Some(name) = o.get("value").and_then(Value::as_str)
                {
                    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
                    let stem = file
                        .rsplit_once('.')
                        .map_or(file, |(s, _)| s)
                        .split('@')
                        .next()
                        .unwrap_or(file)
                        .to_lowercase();
                    if let Some(path) = self.assets.get(&stem) {
                        o.insert("path".into(), Value::String(path.to_string_lossy().into()));
                    }
                }
                for child in o.values_mut() {
                    self.attach_assets(child);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|v| self.attach_assets(v)),
            _ => {}
        }
    }

    /// Applies the game's `patchstate` to the context's `state`.
    pub fn patch_state(&mut self, patch: &Value) -> Result<(), String> {
        if !self.context.is_object() {
            self.context = serde_json::json!({});
        }
        let state = self
            .context
            .as_object_mut()
            .expect("object")
            .entry("state")
            .or_insert_with(|| Value::Object(Map::new()));
        apply_patch(state, patch)
    }
}

// ---------------------------------------------------------------------------- references

/// Looks up a JSON Pointer (`/a/b/0`, `~1` and `~0` escapes).
fn pointer<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() {
        return Some(root);
    }
    root.pointer(path)
}

/// Replaces every `{"$ref": ...}` with what it points at. `#/...` points into the
/// layout itself; `<anything>context.json#/...` into the context file.
pub fn resolve(value: &Value, layout: &Value, context: &Value, depth: usize) -> Value {
    if depth > MAX_REF_DEPTH {
        return Value::Null;
    }
    match value {
        Value::Object(o) => {
            if let Some(reference) = o.get("$ref").and_then(Value::as_str) {
                let (file, path) = reference.split_once('#').unwrap_or((reference, ""));
                let root = if file.is_empty() {
                    Some(layout)
                } else if file.to_lowercase().ends_with("context.json") {
                    Some(context)
                } else {
                    None
                };
                let target = root.and_then(|r| pointer(r, path)).cloned();
                let mut out = match target {
                    Some(t) => resolve(&t, layout, context, depth + 1),
                    None => Value::Null,
                };
                // Keys next to `$ref` add to (or override) what it points at.
                if let Value::Object(target) = &mut out {
                    for (k, v) in o.iter().filter(|(k, _)| *k != "$ref") {
                        target.insert(k.clone(), resolve(v, layout, context, depth + 1));
                    }
                }
                return out;
            }
            Value::Object(
                o.iter()
                    .map(|(k, v)| (k.clone(), resolve(v, layout, context, depth)))
                    .collect(),
            )
        }
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|v| resolve(v, layout, context, depth))
                .collect(),
        ),
        other => other.clone(),
    }
}

// ---------------------------------------------------------------------------- JSON Patch

fn unescape(token: &str) -> String {
    token.replace("~1", "/").replace("~0", "~")
}

/// Splits `/a/b` into the parent path and the last token.
fn split_path(path: &str) -> Result<(String, String), String> {
    if path.is_empty() {
        return Err("can't change the whole state".into());
    }
    let (parent, last) = path.rsplit_once('/').ok_or("bad patch path")?;
    Ok((parent.to_owned(), unescape(last)))
}

fn put(root: &mut Value, path: &str, value: Value, insert: bool) -> Result<(), String> {
    let (parent, key) = split_path(path)?;
    let target = root
        .pointer_mut(&parent)
        .ok_or_else(|| format!("{parent} isn't in the state"))?;
    match target {
        Value::Object(o) => {
            o.insert(key, value);
        }
        Value::Array(a) => {
            if key == "-" {
                a.push(value);
            } else {
                let i: usize = key.parse().map_err(|_| format!("bad index {key}"))?;
                if insert && i <= a.len() {
                    a.insert(i, value);
                } else if !insert && i < a.len() {
                    a[i] = value;
                } else {
                    return Err(format!("index {i} out of range"));
                }
            }
        }
        _ => return Err(format!("{parent} can't hold {key}")),
    }
    Ok(())
}

fn take(root: &mut Value, path: &str) -> Result<Value, String> {
    let (parent, key) = split_path(path)?;
    let target = root
        .pointer_mut(&parent)
        .ok_or_else(|| format!("{parent} isn't in the state"))?;
    match target {
        Value::Object(o) => o
            .remove(&key)
            .ok_or_else(|| format!("{path} isn't in the state")),
        Value::Array(a) => {
            let i: usize = key.parse().map_err(|_| format!("bad index {key}"))?;
            (i < a.len())
                .then(|| a.remove(i))
                .ok_or_else(|| format!("index {i} out of range"))
        }
        _ => Err(format!("{path} isn't in the state")),
    }
}

/// Applies an RFC 6902 patch (add, remove, replace, move, copy, test). On an error
/// the state is left as it was.
pub fn apply_patch(state: &mut Value, patch: &Value) -> Result<(), String> {
    let ops = patch.as_array().ok_or("patch isn't a list")?;
    let mut work = state.clone();
    for op in ops {
        let kind = op.get("op").and_then(Value::as_str).unwrap_or("");
        let path = op.get("path").and_then(Value::as_str).unwrap_or("");
        let value = || op.get("value").cloned().ok_or("patch has no value");
        match kind {
            "add" => put(&mut work, path, value()?, true)?,
            "replace" => {
                if path.is_empty() {
                    work = value()?;
                } else {
                    take(&mut work, path)?;
                    put(&mut work, path, value()?, true)?;
                }
            }
            "remove" => {
                take(&mut work, path)?;
            }
            "move" | "copy" => {
                let from = op.get("from").and_then(Value::as_str).unwrap_or("");
                let moved = if kind == "move" {
                    take(&mut work, from)?
                } else {
                    work.pointer(from).cloned().ok_or("copy source missing")?
                };
                put(&mut work, path, moved, true)?;
            }
            "test" => {
                if work.pointer(path) != Some(&value()?) {
                    return Err(format!("test failed at {path}"));
                }
            }
            other => return Err(format!("unknown patch op {other:?}")),
        }
    }
    *state = work;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A stored (uncompressed) zip, enough for the reader.
    fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut directory = Vec::new();
        for (name, data) in files {
            let offset = out.len() as u32;
            let crc = 0u32; // not checked
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);

            directory.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            directory.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            directory.extend_from_slice(&crc.to_le_bytes());
            directory.extend_from_slice(&(data.len() as u32).to_le_bytes());
            directory.extend_from_slice(&(data.len() as u32).to_le_bytes());
            directory.extend_from_slice(&(name.len() as u16).to_le_bytes());
            directory.extend_from_slice(&[0; 12]);
            directory.extend_from_slice(&offset.to_le_bytes());
            directory.extend_from_slice(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend_from_slice(&directory);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn deflated_zip(name: &str, data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut enc =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(data).unwrap();
        let packed = enc.finish().unwrap();
        let mut zip = stored_zip(&[(name, &packed)]);
        // Mark it deflated with the real unpacked size (local header and directory).
        zip[8] = 8;
        zip[22..26].copy_from_slice(&(data.len() as u32).to_le_bytes());
        let dir = 30 + name.len() + packed.len();
        zip[dir + 10] = 8;
        zip[dir + 24..dir + 28].copy_from_slice(&(data.len() as u32).to_le_bytes());
        zip
    }

    #[test]
    fn unzips_stored_and_deflated_files() {
        let zip = stored_zip(&[("a/b.json", b"{}"), ("dir/", b""), ("c.txt", b"hello")]);
        let files = unzip(&zip).unwrap();
        let names: Vec<_> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a/b.json", "c.txt"]);
        assert_eq!(files[1].data, b"hello");

        let text = b"touch layout ".repeat(50);
        let files = unzip(&deflated_zip("x.json", &text)).unwrap();
        assert_eq!(files[0].data, text);

        assert!(unzip(b"not a zip").is_err());
    }

    #[test]
    fn refuses_unsafe_paths() {
        assert_eq!(
            safe_relative("./Layouts/en/a.json"),
            Some(PathBuf::from("Layouts/en/a.json"))
        );
        assert_eq!(safe_relative("../etc/passwd"), None);
        assert_eq!(safe_relative("a/../../b"), None);
        assert_eq!(safe_relative("C:\\x"), None);
        assert_eq!(safe_relative("/abs/file"), Some(PathBuf::from("abs/file")));
        assert_eq!(safe_relative(""), None);
    }

    #[test]
    fn resolves_layout_and_context_references() {
        let layout = json!({
            "definitions": { "jump": { "type": "button", "action": "gamepadA" } },
            "content": {
                "right": { "outer": [
                    { "$ref": "#/definitions/jump" },
                    { "$ref": "#/definitions/jump", "action": "gamepadB" },
                    { "type": "button", "visible": { "$ref": "../../context.json#/state/showReload" } },
                ] }
            }
        });
        let context = json!({ "state": { "showReload": false } });
        let mut value = resolve(&layout, &layout, &context, 0);
        value.as_object_mut().unwrap().remove("definitions");
        assert_eq!(
            value,
            json!({ "content": { "right": { "outer": [
                { "type": "button", "action": "gamepadA" },
                { "type": "button", "action": "gamepadB" },
                { "type": "button", "visible": false },
            ] } } })
        );
        // A loop ends instead of running forever.
        let looping = json!({ "a": { "$ref": "#/a" } });
        assert!(resolve(&looping, &looping, &context, 0).get("a").is_some());
    }

    #[test]
    fn patches_state() {
        let mut state = json!({ "showReload": false, "list": [1, 2] });
        apply_patch(
            &mut state,
            &json!([
                { "op": "replace", "path": "/showReload", "value": true },
                { "op": "add", "path": "/list/-", "value": 3 },
                { "op": "add", "path": "/new", "value": "x" },
                { "op": "remove", "path": "/list/0" },
            ]),
        )
        .unwrap();
        assert_eq!(
            state,
            json!({ "showReload": true, "list": [2, 3], "new": "x" })
        );
        // A failing op leaves the state alone.
        let before = state.clone();
        assert!(
            apply_patch(
                &mut state,
                &json!([
                    { "op": "replace", "path": "/showReload", "value": false },
                    { "op": "remove", "path": "/missing" },
                ])
            )
            .is_err()
        );
        assert_eq!(state, before);
    }

    #[test]
    fn reads_an_unpacked_bundle() {
        let dir = std::env::temp_dir().join(format!("nexus-tak-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |rel: &str, data: &[u8]| {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, data).unwrap();
        };
        write(
            "takxmanifest.json",
            br#"{"version":"3.1.0.0","versionName":"Launch","defaultLayout":"onfoot","layouts":"./Layouts/","context":"context.json"}"#,
        );
        write(
            "Layouts/neutral/onfoot.json",
            br#"{"content":{"name":"neutral"}}"#,
        );
        write(
            "Layouts/en/onfoot.json",
            br#"{"content":{"name":"english"}}"#,
        );
        write(
            "Layouts/neutral/driving.json",
            br#"{"content":{"face":{"type":"asset","value":"Horn"},"on":{"$ref":"../../context.json#/state/x"}}}"#,
        );
        write("context.json", br#"{"state":{"x":1}}"#);
        write("assets/neutral/@1x/horn.png", b"1");
        write("assets/neutral/@3x/horn.png", b"3");
        let mut bundle = read_bundle(&dir, "en-AU").unwrap();
        assert_eq!(bundle.version, "3.1.0.0");
        assert_eq!(bundle.version_name, "Launch");
        assert_eq!(bundle.default_layout, "onfoot");
        let layouts = bundle.resolved();
        assert_eq!(layouts["onfoot"]["content"]["name"], "english");
        assert_eq!(layouts["driving"]["content"]["on"], 1);
        let path = layouts["driving"]["content"]["face"]["path"]
            .as_str()
            .unwrap();
        assert!(path.ends_with("horn.png") && path.contains("@3x"), "{path}");

        bundle
            .patch_state(&json!([{ "op": "replace", "path": "/x", "value": 2 }]))
            .unwrap();
        assert_eq!(bundle.resolved()["driving"]["content"]["on"], 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
