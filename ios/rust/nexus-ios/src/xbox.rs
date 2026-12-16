//! Xbox services for the iOS app: the cloud library (titles + Game Pass catalog art),
//! profile, friends, achievements and console power. Every call runs on the tokio
//! runtime and reports back as one JSON event.

use std::collections::HashMap;
use std::sync::Arc;

use nexus_proto::models::{CloudLibraryItem, XCloudTitlesResponse};
use nexus_xbox::catalog::CatalogQuery;
use nexus_xbox::xbl::PowerCommand;
use serde_json::{Value, json};

use crate::Inner;

/// How many recently played titles the library asks for.
const MRU_LIMIT: u32 = 25;

/// The catalog market/language for a locale such as `en-GB`.
pub(crate) fn catalog_query_for(locale: &str) -> CatalogQuery {
    let code =
        nexus_proto::locales::find(locale).map_or(nexus_proto::locales::DEFAULT_LOCALE, |l| l.code);
    CatalogQuery {
        market: nexus_proto::locales::market_for(code),
        language: code.to_owned(),
        ..CatalogQuery::default()
    }
}

/// Builds the library list: titles the account can play, recent ones first (in MRU
/// order), then the rest alphabetically.
pub(crate) fn library_items(
    titles: &XCloudTitlesResponse,
    mru: Option<&XCloudTitlesResponse>,
    licensed_only: bool,
) -> Vec<CloudLibraryItem> {
    let mru_order: Vec<&str> = mru
        .map(|m| m.results.iter().map(|t| t.title_id.as_str()).collect())
        .unwrap_or_default();
    let mut items: Vec<CloudLibraryItem> = titles
        .results
        .iter()
        .filter(|dto| !licensed_only || dto.has_entitlement)
        .map(|dto| {
            CloudLibraryItem::from_title_dto(dto, mru_order.contains(&dto.title_id.as_str()))
        })
        .collect();
    let rank = |item: &CloudLibraryItem| {
        mru_order
            .iter()
            .position(|id| *id == item.title_id)
            .unwrap_or(usize::MAX)
    };
    items.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    items
}

/// Whether the catalog has filled in this item (name and art).
pub(crate) fn is_resolved(item: &CloudLibraryItem) -> bool {
    !(item.art_url.is_empty() && item.poster_image_url.is_empty() && item.hero_image_url.is_empty())
}

fn unresolved_products(items: &[CloudLibraryItem]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !item.product_id.is_empty() && !is_resolved(item) && !out.contains(&item.product_id) {
            out.push(item.product_id.clone());
        }
    }
    out
}

/// Applies catalog products by product id (exact), else by xCloud title id. One
/// product can serve several items (editions that share a product).
pub(crate) fn apply_products(
    items: &mut [CloudLibraryItem],
    by_product: &HashMap<String, Vec<usize>>,
    by_title: &HashMap<String, Vec<usize>>,
    products: &[nexus_proto::models::CatalogProduct],
) {
    for product in products {
        let targets = by_product
            .get(&product.product_id.to_lowercase())
            .filter(|_| !product.product_id.is_empty())
            .or_else(|| {
                by_title
                    .get(&product.xcloud_title_id.to_lowercase())
                    .filter(|_| !product.xcloud_title_id.is_empty())
            });
        for &i in targets.into_iter().flatten() {
            items[i].apply_catalog_product(product);
        }
    }
}

/// The Microsoft Store catalog lists each product's images by purpose; "Logo" is the
/// game's own logo. Returns the widest one, as an https URL ("" when there is none).
pub(crate) fn pick_logo(value: &Value) -> String {
    let images = value
        .pointer("/Products/0/LocalizedProperties/0/Images")
        .and_then(Value::as_array);
    let best = images
        .into_iter()
        .flatten()
        .filter(|i| i.get("ImagePurpose").and_then(Value::as_str) == Some("Logo"))
        .max_by_key(|i| i.get("Width").and_then(Value::as_i64).unwrap_or(0));
    let uri = best
        .and_then(|i| i.get("Uri"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if let Some(rest) = uri.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        uri.to_owned()
    }
}

/// The best image of each purpose for one store product, as `https://` URLs.
fn product_image(images: &[Value], purposes: &[&str]) -> String {
    for purpose in purposes {
        let best = images
            .iter()
            .filter(|i| i.get("ImagePurpose").and_then(Value::as_str) == Some(*purpose))
            .max_by_key(|i| i.get("Width").and_then(Value::as_i64).unwrap_or(0));
        if let Some(uri) = best.and_then(|i| i.get("Uri")).and_then(Value::as_str) {
            return match uri.strip_prefix("//") {
                Some(rest) => format!("https://{rest}"),
                None => uri.to_owned(),
            };
        }
    }
    String::new()
}

/// Store details (name, publisher, description and art) by product id, from a
/// `displaycatalog` `products?bigIds=` response.
pub(crate) fn store_details(value: &Value) -> HashMap<String, Value> {
    let mut out = HashMap::new();
    for product in value["Products"].as_array().into_iter().flatten() {
        let id = product["ProductId"].as_str().unwrap_or_default();
        let props = &product["LocalizedProperties"][0];
        let images: Vec<Value> = props["Images"].as_array().cloned().unwrap_or_default();
        let categories: Vec<Value> = product["Properties"]["Categories"]
            .as_array()
            .cloned()
            .or_else(|| {
                product["Properties"]["Category"]
                    .as_str()
                    .map(|c| vec![Value::String(c.to_owned())])
            })
            .unwrap_or_default();
        out.insert(
            id.to_owned(),
            json!({
                "name": props["ProductTitle"].as_str().unwrap_or_default(),
                "publisher": props["PublisherName"].as_str().unwrap_or_default(),
                "developer": props["DeveloperName"].as_str().unwrap_or_default(),
                "summary": props["ShortDescription"].as_str().unwrap_or_default(),
                "description": props["ProductDescription"].as_str().unwrap_or_default(),
                "poster": product_image(&images, &["Poster", "BoxArt"]),
                "hero": product_image(&images, &["SuperHeroArt", "TitledHeroArt", "BrandedKeyArt"]),
                "titledHero": product_image(&images, &["TitledHeroArt", "BrandedKeyArt"]),
                "logo": product_image(&images, &["Logo"]),
                "categories": categories,
            }),
        );
    }
    out
}

fn items_json(items: &[CloudLibraryItem]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|item| serde_json::to_value(item).unwrap_or(Value::Null))
            .collect(),
    )
}

impl Inner {
    fn web(&self) -> (String, String) {
        let web = self.web_token.lock();
        (web.0.clone(), web.1.clone())
    }

    /// `library {licensedOnly}` → `library {items, complete}` (sent again as catalog
    /// art arrives).
    pub(crate) fn library(self: &Arc<Self>, licensed_only: bool) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            if this.api.gs_token().is_empty() {
                return this.host.event(&json!({
                    "type": "library", "items": [], "complete": true, "available": false,
                }));
            }
            let (titles, mru) = tokio::join!(
                this.api.get_cloud_titles(),
                this.api.get_cloud_titles_mru(MRU_LIMIT)
            );
            let titles = match titles {
                Ok(titles) => titles,
                Err(e) => return this.error("library", &e),
            };
            log_touch_bundles(&titles);
            log_cloud_touch_bundle_url(&this, &titles);
            let mut items = library_items(&titles, mru.as_ref().ok(), licensed_only);
            this.host.event(&json!({
                "type": "library", "items": items_json(&items), "complete": false, "available": true,
            }));

            let mut by_title: HashMap<String, Vec<usize>> = HashMap::new();
            let mut by_product: HashMap<String, Vec<usize>> = HashMap::new();
            for (i, item) in items.iter().enumerate() {
                by_title.entry(item.title_id.to_lowercase()).or_default().push(i);
                by_product.entry(item.product_id.to_lowercase()).or_default().push(i);
            }
            let primary = catalog_query_for(&this.settings.lock().locale);
            // A product can be missing from one market's catalog or lost with a failed
            // batch: retry what is still unresolved, then fall back to the US catalog.
            let mut queries = vec![primary.clone(), primary.clone()];
            let us = CatalogQuery::default();
            if us.market != primary.market || us.language != primary.language {
                queries.push(us);
            }
            let mut first_batch = true;
            for query in &queries {
                let missing = unresolved_products(&items);
                if missing.is_empty() {
                    break;
                }
                let result = this
                    .catalog
                    .hydrate_products(missing, query, |products| {
                        apply_products(&mut items, &by_product, &by_title, products);
                        // The first batch holds the recent games: show their art at once.
                        if first_batch {
                            first_batch = false;
                            this.host.event(&json!({
                                "type": "library", "items": items_json(&items), "complete": false, "available": true,
                            }));
                        }
                    })
                    .await;
                if let Err(e) = result {
                    tracing::warn!(target: crate::LOG, "catalog ({}): {e}", query.market);
                }
            }
            let left = unresolved_products(&items).len();
            if left > 0 {
                tracing::warn!(target: crate::LOG, "catalog: {left} products without details");
            }
            this.host.event(&json!({
                "type": "library", "items": items_json(&items), "complete": true, "available": true,
            }));
        });
    }

    /// `gameLogo {productId, titleId}` → `gameLogo {titleId, url}` ("" when the store
    /// has no logo for the game).
    pub(crate) fn game_logo(self: &Arc<Self>, product_id: String, title_id: String) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            let query = catalog_query_for(&this.settings.lock().locale);
            let mut url = String::new();
            if !product_id.is_empty() {
                let request = format!(
                    "https://displaycatalog.mp.microsoft.com/v7.0/products?bigIds={}&market={}&languages={}",
                    product_id, query.market, query.language
                );
                match this.http.get(&request, Vec::new()).await {
                    Ok(response) if response.is_success() => {
                        if let Ok(value) = serde_json::from_slice::<Value>(&response.body) {
                            url = pick_logo(&value);
                        }
                    }
                    Ok(response) => {
                        tracing::warn!(target: crate::LOG, "store logo: HTTP {}", response.status)
                    }
                    Err(e) => tracing::warn!(target: crate::LOG, "store logo: {e}"),
                }
            }
            this.host.event(&json!({ "type": "gameLogo", "titleId": title_id, "url": url }));
        });
    }

    /// `profile` → `profile {xuid, gamertag, displayName, gamerpicUrl}`.
    pub(crate) fn profile(self: &Arc<Self>) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            let (uhs, token) = this.web();
            match this.xbl.profile(&uhs, &token).await {
                Ok(p) => {
                    *this.xuid.lock() = p.xuid.clone();
                    this.host.event(&json!({
                        "type": "profile",
                        "xuid": p.xuid,
                        "gamertag": p.gamertag,
                        "displayName": p.display_name,
                        "gamerpicUrl": p.gamerpic_url,
                    }));
                }
                Err(e) => this.error("profile", &e),
            }
        });
    }

    /// `friends` → `friends {items}` (snake_case fields of `Friend`).
    pub(crate) fn friends(self: &Arc<Self>) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            let (uhs, token) = this.web();
            match this.xbl.friends(&uhs, &token).await {
                Ok(list) => this
                    .host
                    .event(&json!({ "type": "friends", "items": list })),
                Err(e) => this.error("friends", &e),
            }
        });
    }

    /// `titleHistory {xuid?}` → `titleHistory {xuid, items}`.
    pub(crate) fn title_history(self: &Arc<Self>, xuid: String) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            let (uhs, token) = this.web();
            let xuid = if xuid.is_empty() {
                this.xuid.lock().clone()
            } else {
                xuid
            };
            if xuid.is_empty() {
                return this.error("titleHistory", "Profile not loaded yet");
            }
            match this.xbl.title_history(&uhs, &token, &xuid).await {
                Ok(list) => this.host.event(&json!({
                    "type": "titleHistory", "xuid": xuid, "items": list,
                })),
                Err(e) => this.error("titleHistory", &e),
            }
        });
    }

    /// `achievements {titleId, xuid?}` → `achievements {titleId, items}`.
    pub(crate) fn achievements(self: &Arc<Self>, title_id: String, xuid: String) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            let (uhs, token) = this.web();
            let xuid = if xuid.is_empty() {
                this.xuid.lock().clone()
            } else {
                xuid
            };
            match this.xbl.achievements(&uhs, &token, &xuid, &title_id).await {
                Ok(list) => this.host.event(&json!({
                    "type": "achievements", "titleId": title_id, "items": list,
                })),
                Err(e) => this.error("achievements", &e),
            }
        });
    }

    /// Store details for up to 20 product ids per request.
    async fn store_lookup(&self, ids: &[String]) -> HashMap<String, Value> {
        let query = catalog_query_for(&self.settings.lock().locale);
        let mut out = HashMap::new();
        for chunk in ids.chunks(20) {
            let request = format!(
                "https://displaycatalog.mp.microsoft.com/v7.0/products?bigIds={}&market={}&languages={}",
                chunk.join(","),
                query.market,
                query.language
            );
            match self.http.get(&request, Vec::new()).await {
                Ok(response) if response.is_success() => {
                    if let Ok(value) = serde_json::from_slice::<Value>(&response.body) {
                        out.extend(store_details(&value));
                    }
                }
                Ok(response) => {
                    tracing::warn!(target: crate::LOG, "store details: HTTP {}", response.status)
                }
                Err(e) => tracing::warn!(target: crate::LOG, "store details: {e}"),
            }
        }
        out
    }

    /// `installedApps {consoleId}` → `installedApps {consoleId, items}`: the games on
    /// the console, with their store name and art.
    pub(crate) fn installed_apps(self: &Arc<Self>, console_id: String) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            let (uhs, token) = this.web();
            let apps = match this.xbl.installed_apps(&uhs, &token, &console_id).await {
                Ok(apps) => apps,
                Err(e) => {
                    tracing::warn!(target: crate::LOG, "installed apps: {e}");
                    return this.host.event(&json!({
                        "type": "installedApps", "consoleId": console_id, "items": [], "ok": false,
                    }));
                }
            };
            let games: Vec<_> = apps.into_iter().filter(|a| a.is_game).collect();
            let ids: Vec<String> = games.iter().map(|g| g.product_id.clone()).collect();
            let details = this.store_lookup(&ids).await;
            let items: Vec<Value> = games
                .iter()
                .map(|g| {
                    let mut item = details
                        .get(&g.product_id)
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    if item["name"].as_str().unwrap_or_default().is_empty() {
                        item["name"] = json!(g.name);
                    }
                    item["productId"] = json!(g.product_id);
                    item["titleId"] = json!(g.title_id);
                    item["lastActive"] = json!(g.last_active);
                    item
                })
                .collect();
            this.host.event(&json!({
                "type": "installedApps", "consoleId": console_id, "items": items, "ok": true,
            }));
        });
    }

    /// `launch {consoleId, productId}` → `launch {consoleId, productId, ok}`.
    pub(crate) fn launch(self: &Arc<Self>, console_id: String, product_id: String) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            let (uhs, token) = this.web();
            let result = this.xbl.launch(&uhs, &token, &console_id, &product_id).await;
            if let Err(e) = &result {
                tracing::warn!(target: crate::LOG, "console launch: {e}");
            }
            this.host.event(&json!({
                "type": "launch", "consoleId": console_id, "productId": product_id, "ok": result.is_ok(),
                "message": result.err().map(|e| e.to_string()).unwrap_or_default(),
            }));
        });
    }

    /// `power {consoleId, on}` → `power {consoleId, ok}`.
    pub(crate) fn power(self: &Arc<Self>, console_id: String, on: bool) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            let (uhs, token) = this.web();
            let command = if on { PowerCommand::WakeUp } else { PowerCommand::TurnOff };
            let result = this.xbl.power(&uhs, &token, &console_id, command).await;
            if let Err(e) = &result {
                this.error(
                    "power",
                    format!("Couldn't reach the console. Make sure Remote features and Sleep power mode are on. ({e})"),
                );
            }
            this.host.event(&json!({
                "type": "power", "consoleId": console_id, "ok": result.is_ok(),
            }));
        });
    }
}

/// Writes what the cloud game list says about official touch layout bundles to the
/// log, once per launch, so a shared log shows their shape and where they come from.
/// Share log still removes tokens and other private details.
fn log_touch_bundles(titles: &XCloudTitlesResponse) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let with: Vec<_> = titles
            .results
            .iter()
            .filter(|t| !t.supported_tabs.is_empty())
            .collect();
        tracing::info!(
            target: crate::LOG,
            "touch bundles: {} of {} cloud games list official touch layouts",
            with.len(),
            titles.results.len()
        );
        for title in with.iter().take(3) {
            let tabs: String = title.supported_tabs.chars().take(4000).collect();
            tracing::info!(
                target: crate::LOG,
                "touch bundles for {} ({}, inputs {:?}): {tabs}",
                title.title_id,
                title.product_id,
                title.supported_input_types
            );
        }
    });
}

/// Writes what the Remote Play service says about a running game's official touch
/// layouts to the log: the input settings it lists for the title, and where the
/// first layout bundle would download from. Once per game per launch, and only
/// reads. Share log still removes tokens and other private details.
pub(crate) async fn log_remote_touch_bundles(
    api: Arc<nexus_xbox::client::XCloudApiClient>,
    info: nexus_proto::channels::message::TitleInfo,
) {
    static SEEN: parking_lot::Mutex<Vec<String>> = parking_lot::Mutex::new(Vec::new());
    {
        let mut seen = SEEN.lock();
        if seen.contains(&info.xbox_title_id) {
            return;
        }
        seen.push(info.xbox_title_id.clone());
    }
    let id = &info.xbox_title_id;
    let configs = match api
        .get_input_configs(std::slice::from_ref(&info.xbox_title_id))
        .await
    {
        Ok(configs) => configs,
        Err(e) => {
            tracing::info!(target: crate::LOG, "remote touch bundles for {id} ({}): request failed: {e}", info.hex);
            return;
        }
    };
    let text: String = configs.to_string().chars().take(4000).collect();
    tracing::info!(target: crate::LOG, "remote touch bundles for {id} ({}): {text}", info.hex);
    let first_tab = configs
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("supportedTabs")?.as_array())
        .flatten()
        .find_map(|tab| tab.get("id")?.as_str().map(str::to_owned));
    let Some(tab) = first_tab else {
        tracing::info!(target: crate::LOG, "remote touch bundles for {id}: no official touch layout listed");
        return;
    };
    log_touch_bundle_url("remote", &api, &tab).await;
}

/// Asks where an official touch layout bundle downloads from and logs the
/// address without its query string (only the parameter names), so the log shows
/// the host and path but nothing that would open the file.
async fn log_touch_bundle_url(kind: &str, api: &nexus_xbox::client::XCloudApiClient, tab: &str) {
    match api.get_touch_bundle_url(tab).await {
        Ok(url) => {
            let (base, query) = url.split_once('?').unwrap_or((url.as_str(), ""));
            let names: Vec<&str> = query
                .split('&')
                .filter_map(|pair| pair.split('=').next())
                .filter(|name| !name.is_empty())
                .collect();
            let base: String = base.chars().take(500).collect();
            tracing::info!(
                target: crate::LOG,
                "{kind} touch bundle {tab} downloads from: {base} (query parameters: {names:?})"
            );
        }
        Err(e) => {
            tracing::info!(target: crate::LOG, "{kind} touch bundle {tab}: download address request failed: {e}");
        }
    }
}

/// Once per launch, asks the cloud service where the first listed touch layout
/// bundle downloads from, and logs it.
fn log_cloud_touch_bundle_url(inner: &Arc<Inner>, titles: &XCloudTitlesResponse) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let tab = titles.results.iter().find_map(|title| {
        let tabs: Value = serde_json::from_str(&title.supported_tabs).ok()?;
        tabs.as_array()?
            .iter()
            .find_map(|tab| tab.get("id")?.as_str().map(str::to_owned))
    });
    let Some(tab) = tab else { return };
    ONCE.call_once(|| {
        let api = Arc::clone(&inner.api);
        inner.runtime.spawn(async move {
            log_touch_bundle_url("cloud", &api, &tab).await;
        });
    });
}
