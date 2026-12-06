// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! NexusOS: friends, presence and achievements (read-only).
//!
//! Loads on demand only — when the Social tab, Home's friends rail, a game page or the
//! guide asks — with a minimum interval between friend-list refreshes. Nothing is polled
//! in the background or while streaming, nothing is written to Xbox Live, and nothing
//! is stored on disk: the data lives in memory for this run.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use tokio::runtime::Handle as RuntimeHandle;

use nexus_xbox::social::{Achievement, Friend, TitleProgress};
use nexus_xbox::xbl::XboxLiveClient;

use crate::services::WebToken;
use crate::state::{Handle, Repaint};

const LOG: &str = "Social";
/// Friends are refreshed at most this often, however often a screen asks.
pub const FRIENDS_MIN_INTERVAL: Duration = Duration::from_secs(60);
/// Title progress and per-title achievements: at most this often.
pub const PROGRESS_MIN_INTERVAL: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AchievementList {
    pub items: Vec<Achievement>,
    pub loading: bool,
    pub error: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SocialSnapshot {
    pub friends: Vec<Friend>,
    pub friends_loaded: bool,
    pub friends_loading: bool,
    pub friends_error: String,
    pub titles: Vec<TitleProgress>,
    pub titles_loaded: bool,
    pub titles_loading: bool,
    pub titles_error: String,
    /// By Xbox Live title id.
    pub achievements: HashMap<String, AchievementList>,
    /// A friend's recently played titles, by xuid.
    pub friend_titles: HashMap<String, FriendTitles>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FriendTitles {
    pub items: Vec<TitleProgress>,
    pub loading: bool,
    pub error: String,
}

impl SocialSnapshot {
    pub fn online_friends(&self) -> impl Iterator<Item = &Friend> {
        self.friends.iter().filter(|f| f.online)
    }
    pub fn friend(&self, xuid: &str) -> Option<&Friend> {
        self.friends.iter().find(|f| f.xuid == xuid)
    }

    /// Friends playing `xbox_title_id` right now.
    pub fn playing(&self, xbox_title_id: &str) -> impl Iterator<Item = &Friend> {
        self.friends.iter().filter(move |f| {
            f.online && !xbox_title_id.is_empty() && f.playing_title_id == xbox_title_id
        })
    }

    pub fn progress_for(&self, xbox_title_id: &str) -> Option<&TitleProgress> {
        if xbox_title_id.is_empty() {
            return None;
        }
        self.titles.iter().find(|t| t.title_id == xbox_title_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocialCommand {
    /// Refresh the friend list (rate-limited unless `force`).
    Friends { force: bool },
    /// Refresh recently played titles for `xuid` (rate-limited unless `force`).
    Titles { xuid: String, force: bool },
    /// Load the achievements of one title.
    Achievements { xuid: String, title_id: String },
    /// Load a friend's recently played titles (their profile page).
    FriendTitles { xuid: String },
    /// Signed out: drop everything.
    Forget,
}

pub type SocialHandle = Handle<SocialSnapshot, SocialCommand>;

/// Whether a refresh is due: never loaded, forced, or older than `min`.
pub fn due(last: Option<Instant>, now: Instant, min: Duration, force: bool) -> bool {
    force || last.is_none_or(|t| now.saturating_duration_since(t) >= min)
}

struct Controller {
    snapshot: Arc<RwLock<SocialSnapshot>>,
    xbl: Arc<XboxLiveClient>,
    web: Arc<RwLock<WebToken>>,
    repaint: Repaint,
    runtime: RuntimeHandle,
    last_friends: parking_lot::Mutex<Option<Instant>>,
    last_titles: parking_lot::Mutex<Option<Instant>>,
    last_achievements: parking_lot::Mutex<HashMap<String, Instant>>,
}

pub fn spawn(
    xbl: Arc<XboxLiveClient>,
    web: Arc<RwLock<WebToken>>,
    repaint: Repaint,
    runtime: RuntimeHandle,
) -> SocialHandle {
    let (handle, snapshot, commands) = Handle::new(SocialSnapshot::default());
    let controller = Arc::new(Controller {
        snapshot,
        xbl,
        web,
        repaint,
        runtime,
        last_friends: Default::default(),
        last_titles: Default::default(),
        last_achievements: Default::default(),
    });
    let _ = std::thread::Builder::new()
        .name("nexus-social".into())
        .spawn(move || {
            while let Ok(command) = commands.recv() {
                controller.handle(command);
            }
        });
    handle
}

impl Controller {
    fn update(&self, f: impl FnOnce(&mut SocialSnapshot)) {
        f(&mut self.snapshot.write());
        (self.repaint)();
    }

    fn handle(self: &Arc<Self>, command: SocialCommand) {
        let now = Instant::now();
        match command {
            SocialCommand::Friends { force } => {
                {
                    let mut last = self.last_friends.lock();
                    if self.snapshot.read().friends_loading
                        || !due(*last, now, FRIENDS_MIN_INTERVAL, force)
                    {
                        return;
                    }
                    *last = Some(now);
                }
                self.update(|s| s.friends_loading = true);
                let this = Arc::clone(self);
                self.runtime.spawn(async move {
                    let web = this.web.read().clone();
                    let result = this.xbl.friends(&web.uhs, &web.token).await;
                    this.update(|s| {
                        s.friends_loading = false;
                        s.friends_loaded = true;
                        match result {
                            Ok(friends) => {
                                s.friends = friends;
                                s.friends_error.clear();
                            }
                            Err(e) => {
                                tracing::warn!(target: LOG, "friends unavailable: {e}");
                                s.friends_error =
                                    "Couldn't load your friends. Check your connection.".into();
                            }
                        }
                    });
                });
            }
            SocialCommand::Titles { xuid, force } => {
                {
                    let mut last = self.last_titles.lock();
                    if xuid.is_empty()
                        || self.snapshot.read().titles_loading
                        || !due(*last, now, PROGRESS_MIN_INTERVAL, force)
                    {
                        return;
                    }
                    *last = Some(now);
                }
                self.update(|s| s.titles_loading = true);
                let this = Arc::clone(self);
                self.runtime.spawn(async move {
                    let web = this.web.read().clone();
                    let result = this.xbl.title_history(&web.uhs, &web.token, &xuid).await;
                    this.update(|s| {
                        s.titles_loading = false;
                        s.titles_loaded = true;
                        match result {
                            Ok(titles) => {
                                s.titles = titles;
                                s.titles_error.clear();
                            }
                            Err(e) => {
                                tracing::warn!(target: LOG, "achievement progress unavailable: {e}");
                                s.titles_error =
                                    "Couldn't load your achievements. Check your connection."
                                        .into();
                            }
                        }
                    });
                });
            }
            SocialCommand::Achievements { xuid, title_id } => {
                {
                    let mut last = self.last_achievements.lock();
                    let busy = self
                        .snapshot
                        .read()
                        .achievements
                        .get(&title_id)
                        .is_some_and(|l| l.loading);
                    if xuid.is_empty()
                        || title_id.is_empty()
                        || busy
                        || !due(
                            last.get(&title_id).copied(),
                            now,
                            PROGRESS_MIN_INTERVAL,
                            false,
                        )
                    {
                        return;
                    }
                    last.insert(title_id.clone(), now);
                }
                self.update(|s| s.achievements.entry(title_id.clone()).or_default().loading = true);
                let this = Arc::clone(self);
                self.runtime.spawn(async move {
                    let web = this.web.read().clone();
                    let result = this
                        .xbl
                        .achievements(&web.uhs, &web.token, &xuid, &title_id)
                        .await;
                    this.update(|s| {
                        let list = s.achievements.entry(title_id.clone()).or_default();
                        list.loading = false;
                        match result {
                            Ok(items) => {
                                list.items = items;
                                list.error.clear();
                            }
                            Err(e) => {
                                tracing::warn!(target: LOG, "achievements unavailable: {e}");
                                list.error = "Couldn't load achievements for this game.".into();
                            }
                        }
                    });
                });
            }
            SocialCommand::FriendTitles { xuid } => {
                {
                    let key = format!("friend:{xuid}");
                    let mut last = self.last_achievements.lock();
                    let busy = self
                        .snapshot
                        .read()
                        .friend_titles
                        .get(&xuid)
                        .is_some_and(|l| l.loading);
                    if xuid.is_empty()
                        || busy
                        || !due(last.get(&key).copied(), now, PROGRESS_MIN_INTERVAL, false)
                    {
                        return;
                    }
                    last.insert(key, now);
                }
                self.update(|s| s.friend_titles.entry(xuid.clone()).or_default().loading = true);
                let this = Arc::clone(self);
                self.runtime.spawn(async move {
                    let web = this.web.read().clone();
                    let result = this.xbl.title_history(&web.uhs, &web.token, &xuid).await;
                    this.update(|s| {
                        let list = s.friend_titles.entry(xuid.clone()).or_default();
                        list.loading = false;
                        match result {
                            Ok(items) => {
                                list.items = items;
                                list.error.clear();
                            }
                            Err(e) => {
                                tracing::warn!(target: LOG, "friend's games unavailable: {e}");
                                list.error =
                                    "Their games aren't available. They may have made them private."
                                        .into();
                            }
                        }
                    });
                });
            }
            SocialCommand::Forget => {
                *self.last_friends.lock() = None;
                *self.last_titles.lock() = None;
                self.last_achievements.lock().clear();
                self.update(|s| *s = SocialSnapshot::default());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshes_are_rate_limited() {
        let t0 = Instant::now();
        assert!(due(None, t0, FRIENDS_MIN_INTERVAL, false));
        assert!(!due(
            Some(t0),
            t0 + Duration::from_secs(30),
            FRIENDS_MIN_INTERVAL,
            false
        ));
        assert!(due(
            Some(t0),
            t0 + Duration::from_secs(30),
            FRIENDS_MIN_INTERVAL,
            true
        ));
        assert!(due(
            Some(t0),
            t0 + FRIENDS_MIN_INTERVAL,
            FRIENDS_MIN_INTERVAL,
            false
        ));
    }

    #[test]
    fn progress_lookup_needs_an_id() {
        let s = SocialSnapshot {
            titles: vec![TitleProgress {
                title_id: "42".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(s.progress_for("").is_none());
        assert!(s.progress_for("42").is_some());
    }

    #[tokio::test]
    async fn loads_friends_through_the_xbox_live_client() {
        use nexus_xbox::transport::FakeTransport;
        let transport = Arc::new(FakeTransport::default());
        transport.enqueue_json(
            "peoplehub",
            r#"{"people":[{"xuid":"1","gamertag":"Ava","presenceState":"Online","presenceText":"Online"}]}"#,
            200,
        );
        let web = Arc::new(RwLock::new(WebToken {
            uhs: "u".into(),
            token: "t".into(),
        }));
        let handle = spawn(
            Arc::new(XboxLiveClient::new(transport)),
            web,
            Arc::new(|| {}),
            RuntimeHandle::current(),
        );
        handle.send(SocialCommand::Friends { force: false });
        for _ in 0..200 {
            if handle.with(|s| s.friends_loaded) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let snap = handle.read();
        assert_eq!(snap.friends.len(), 1);
        assert_eq!(snap.online_friends().count(), 1);
        // A second request inside the interval is ignored (no new HTTP request queued).
        handle.send(SocialCommand::Friends { force: false });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(handle.with(|s| s.friends_error.is_empty()));
    }
}
