//! Loads the game's official touch layout bundle when a stream starts, keeps a copy
//! on the device, and hands the app the layouts with every reference filled in
//! (`touchBundle` event). Cloud games list their bundles in the title list; on
//! Remote Play the console says which game is running and the service is asked.
//! Every step writes one log line, so a shared log shows whether it worked.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nexus_proto::channels::message::TitleInfo;
use nexus_proto::models::XCloudTitlesResponse;
use nexus_xbox::client::XCloudApiClient;
use nexus_xbox::transport::HttpRequest;
use serde_json::{Value, json};

use crate::touch_bundle::{self, Bundle};
use crate::{Inner, LOG};

/// What is known about the official layouts of the game being streamed.
#[derive(Default)]
pub(crate) struct TouchState {
    /// Bumped whenever the game changes, so a slow download for the last one is dropped.
    generation: u64,
    /// The running game (cloud title id or Xbox title id).
    title: String,
    kind: &'static str,
    tab: String,
    bundle: Option<Bundle>,
    /// Cloud title id (lowercased) → its first bundle id, from the title list.
    cloud_tabs: HashMap<String, String>,
}

/// The first bundle id in a `supportedTabs` list (JSON text or value).
fn first_tab(tabs: &Value) -> Option<String> {
    tabs.as_array()?
        .iter()
        .find_map(|tab| tab.get("id")?.as_str().map(str::to_owned))
}

/// Only letters, digits, `-`, `_` and `.`; never empty or a dot path.
fn file_safe(text: &str) -> String {
    let out: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(80)
        .collect();
    if out.is_empty() || out.chars().all(|c| c == '.') {
        "bundle".into()
    } else {
        out
    }
}

/// Where bundles are kept: next to the log, in the app's Caches folder.
fn cache_root() -> Option<PathBuf> {
    Some(crate::LOG_PATH.get()?.parent()?.join("touch-bundles"))
}

/// The newest copy of a bundle kept for this id, if any.
fn newest_copy(tab_dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(tab_dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().join(".complete").exists())
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// Unpacks a downloaded bundle into `dir` (replacing anything there).
fn unpack(bytes: &[u8], dir: &Path) -> Result<usize, String> {
    let files = touch_bundle::unzip(bytes)?;
    let tmp = dir.with_extension("partial");
    let _ = std::fs::remove_dir_all(&tmp);
    let mut written = 0;
    for file in &files {
        let Some(rel) = touch_bundle::safe_relative(&file.name) else {
            tracing::warn!(target: LOG, "official touch layout: skipped unsafe path {:?}", file.name);
            continue;
        };
        let path = tmp.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, &file.data).map_err(|e| e.to_string())?;
        written += 1;
    }
    std::fs::write(tmp.join(".complete"), b"").map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(dir);
    std::fs::rename(&tmp, dir).map_err(|e| e.to_string())?;
    Ok(written)
}

impl Inner {
    /// Remembers which bundle each cloud game lists (from the title list).
    pub(crate) fn remember_cloud_tabs(&self, titles: &XCloudTitlesResponse) {
        let tabs: HashMap<String, String> = titles
            .results
            .iter()
            .filter(|t| !t.supported_tabs.is_empty())
            .filter_map(|t| {
                let tabs: Value = serde_json::from_str(&t.supported_tabs).ok()?;
                Some((t.title_id.to_lowercase(), first_tab(&tabs)?))
            })
            .collect();
        tracing::info!(target: LOG, "official touch layouts: {} cloud games have one", tabs.len());
        self.touch.lock().cloud_tabs = tabs;
    }

    /// A new stream: forget the last game's layouts (here, in the app and in what the
    /// game is told).
    pub(crate) fn touch_reset(&self) {
        {
            let mut touch = self.touch.lock();
            touch.generation += 1;
            touch.title.clear();
            touch.tab.clear();
            touch.bundle = None;
        }
        self.controller.orchestrator().set_touch_bundle(None);
        self.host
            .event(&json!({ "type": "touchBundle", "ok": false, "layouts": {} }));
    }

    /// A cloud game is starting: load its bundle if it lists one.
    pub(crate) fn touch_cloud(self: &Arc<Self>, title_id: &str) {
        self.touch_reset();
        let (generation, tab) = {
            let mut touch = self.touch.lock();
            touch.title = title_id.to_owned();
            touch.kind = "cloud";
            let tab = touch.cloud_tabs.get(&title_id.to_lowercase()).cloned();
            (touch.generation, tab)
        };
        let Some(tab) = tab else {
            tracing::info!(target: LOG, "official touch layout for {title_id} (cloud): the game doesn't list one");
            return;
        };
        let this = Arc::clone(self);
        let api = Arc::clone(&self.api);
        let title = title_id.to_owned();
        self.runtime.spawn(async move {
            this.touch_load("cloud", api, title, tab, generation).await;
        });
    }

    /// The console says which game is in front (Remote Play): load its bundle.
    pub(crate) fn touch_remote(self: &Arc<Self>, info: &TitleInfo) {
        if !info.focused {
            return;
        }
        let generation = {
            let mut touch = self.touch.lock();
            if touch.title == info.xbox_title_id {
                return;
            }
            touch.generation += 1;
            touch.title = info.xbox_title_id.clone();
            touch.kind = "remote";
            touch.tab.clear();
            touch.bundle = None;
            touch.generation
        };
        self.controller.orchestrator().set_touch_bundle(None);
        self.host
            .event(&json!({ "type": "touchBundle", "ok": false, "layouts": {} }));
        let this = Arc::clone(self);
        let api = Arc::clone(&self.home_api);
        let info = info.clone();
        self.runtime.spawn(async move {
            let id = &info.xbox_title_id;
            let configs = match api.get_input_configs(std::slice::from_ref(id)).await {
                Ok(configs) => configs,
                Err(e) => {
                    tracing::info!(target: LOG, "official touch layout for {id} ({}, remote): lookup failed: {e}", info.hex);
                    return;
                }
            };
            let text: String = configs.to_string().chars().take(2000).collect();
            tracing::info!(target: LOG, "official touch layout for {id} ({}, remote): service says {text}", info.hex);
            let tab = configs
                .as_array()
                .into_iter()
                .flatten()
                .find_map(|entry| first_tab(entry.get("supportedTabs")?));
            let Some(tab) = tab else {
                tracing::info!(target: LOG, "official touch layout for {id} (remote): the game doesn't have one");
                return;
            };
            this.touch_load("remote", api, id.clone(), tab, generation)
                .await;
        });
    }

    fn touch_current(&self, generation: u64) -> bool {
        self.touch.lock().generation == generation
    }

    /// Finds (or downloads) the bundle, reads it and hands it to the app.
    async fn touch_load(
        self: Arc<Self>,
        kind: &'static str,
        api: Arc<XCloudApiClient>,
        title: String,
        tab: String,
        generation: u64,
    ) {
        let what = format!("official touch layout for {title} ({kind}, bundle {tab})");
        let Some(root) = cache_root() else {
            tracing::warn!(target: LOG, "{what}: no folder to keep it in");
            return;
        };
        let tab_dir = root.join(file_safe(&tab));
        let dir = match api.get_touch_bundle_url(&tab).await {
            Ok(url) => {
                // The address ends in the bundle's own id, which changes with each new
                // version: that names the copy kept on the device.
                let key = url
                    .split(['?', '#'])
                    .next()
                    .and_then(|u| u.trim_end_matches('/').rsplit('/').next())
                    .map(file_safe)
                    .unwrap_or_else(|| "bundle".into());
                let dir = tab_dir.join(&key);
                if dir.join(".complete").exists() {
                    tracing::info!(target: LOG, "{what}: using the copy kept from before");
                    dir
                } else {
                    let host = url
                        .split("://")
                        .nth(1)
                        .and_then(|r| r.split('/').next())
                        .unwrap_or("");
                    match self.touch_download(&url, &dir).await {
                        Ok((bytes, files)) => {
                            tracing::info!(target: LOG, "{what}: downloaded {bytes} bytes from {host}, {files} files");
                            // Older versions of this bundle are no longer needed.
                            for entry in std::fs::read_dir(&tab_dir).into_iter().flatten().flatten()
                            {
                                if entry.path() != dir {
                                    let _ = std::fs::remove_dir_all(entry.path());
                                }
                            }
                            dir
                        }
                        Err(e) => {
                            tracing::warn!(target: LOG, "{what}: download from {host} failed: {e}");
                            match newest_copy(&tab_dir) {
                                Some(older) => older,
                                None => return,
                            }
                        }
                    }
                }
            }
            Err(e) => {
                tracing::warn!(target: LOG, "{what}: download address request failed: {e}");
                match newest_copy(&tab_dir) {
                    Some(older) => {
                        tracing::info!(target: LOG, "{what}: using the copy kept from before");
                        older
                    }
                    None => return,
                }
            }
        };
        let locale = self.settings.lock().locale.clone();
        let bundle = match touch_bundle::read_bundle(&dir, &locale) {
            Ok(bundle) => bundle,
            Err(e) => {
                tracing::warn!(target: LOG, "{what}: couldn't read it: {e}");
                // A broken copy shouldn't be used again.
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
        };
        let names: Vec<&str> = bundle.layouts.iter().map(|(n, _)| n.as_str()).collect();
        tracing::info!(
            target: LOG,
            "{what}: version {} ({}), layouts {names:?}, default {}, {} pictures",
            bundle.version,
            bundle.version_name,
            bundle.default_layout,
            bundle.assets.len()
        );
        let metadata = (bundle.version.clone(), bundle.version_name.clone());
        {
            let mut touch = self.touch.lock();
            if touch.generation != generation {
                return;
            }
            touch.tab = tab;
            touch.bundle = Some(bundle);
        }
        self.touch_emit();
        if self.touch_current(generation) {
            self.controller
                .orchestrator()
                .set_touch_bundle(Some(metadata));
        }
    }

    async fn touch_download(&self, url: &str, dir: &Path) -> Result<(usize, usize), String> {
        if !url.starts_with("https://") {
            return Err("the address isn't https".into());
        }
        let response = self
            .http
            .send(HttpRequest {
                url: url.to_owned(),
                timeout: Duration::from_secs(60),
                response_limit: Some(touch_bundle::MAX_BUNDLE_BYTES),
                ..HttpRequest::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        if !response.is_success() {
            return Err(format!("status {}", response.status));
        }
        let files = unpack(&response.body, dir)?;
        Ok((response.body.len(), files))
    }

    /// Sends the app the loaded layouts, resolved against the current state.
    fn touch_emit(&self) {
        let event = {
            let touch = self.touch.lock();
            let Some(bundle) = touch.bundle.as_ref() else {
                return;
            };
            json!({
                "type": "touchBundle",
                "ok": true,
                "kind": touch.kind,
                "title": touch.title,
                "tabId": touch.tab,
                "version": bundle.version,
                "versionName": bundle.version_name,
                "defaultLayout": bundle.default_layout,
                "layouts": bundle.resolved(),
            })
        };
        self.host.event(&event);
    }

    /// The game changed the bundle's state (`patchstate`): apply it and resend.
    pub(crate) fn touch_patch(&self, patch: &str) {
        let Ok(patch) = serde_json::from_str::<Value>(patch) else {
            return;
        };
        let result = {
            let mut touch = self.touch.lock();
            match touch.bundle.as_mut() {
                Some(bundle) => bundle.patch_state(&patch),
                None => return,
            }
        };
        match result {
            Ok(()) => self.touch_emit(),
            Err(e) => {
                tracing::info!(target: LOG, "official touch layout: game's state change not applied: {e}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_file_safe() {
        assert_eq!(file_safe("a1b2-c3_d.e"), "a1b2-c3_d.e");
        assert_eq!(file_safe("../.."), "bundle");
        assert_eq!(file_safe(".."), "bundle");
        assert_eq!(file_safe("x/y?z"), "xyz");
        assert_eq!(file_safe(""), "bundle");
    }

    #[test]
    fn finds_the_first_tab() {
        let tabs: Value =
            serde_json::from_str(r#"[{"id":"9a7c","layoutVersion":"3.1.0.0"},{"id":"b"}]"#)
                .unwrap();
        assert_eq!(first_tab(&tabs).as_deref(), Some("9a7c"));
        assert_eq!(first_tab(&Value::Null), None);
    }
}
