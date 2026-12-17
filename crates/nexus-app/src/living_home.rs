// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Home's living parts, as in the iOS app (0.6.3): what you played last (the Jump back
//! in card), the connection light before you play, how each session went (the light's
//! memory), and the friends you can play alongside.
//!
//! Everything here is local and derived from what NexusOS already has: the play
//! history, the console list, the network link the status bar reads and the stream's
//! own statistics. Nothing is probed or sent, and no network names are stored: the
//! session memory is keyed by the Xbox (or the cloud) and the link kind only.

use nexus_platform::network::NetworkStatus;
use nexus_proto::models::LibraryCard;
use nexus_xbox::social::{Friend, TitleProgress};

use crate::consoles::{ConsoleEntry, ConsoleSnapshot};
use crate::user_data::{SessionHealth, UserData};

/// Past sessions older than this no longer colour the light.
const HEALTH_MEMORY_SECS: u64 = 14 * 86_400;

// ----------------------------------------------------------------------------- last played

/// Where the last thing you played ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Remote Play to one of your consoles.
    Console {
        server_id: String,
        name: String,
        /// Asleep and wakeable: Resume wakes it first.
        wake: bool,
    },
    /// Xbox Cloud Gaming.
    Cloud,
}

/// The last thing you played, offered back in one press on Home.
#[derive(Debug, Clone, PartialEq)]
pub struct LastPlayed {
    pub place: Place,
    /// The game, when known: always for the cloud; for a console, from your title
    /// history when a game shows up as played during that session.
    pub card: Option<LibraryCard>,
    /// The game's name, or the console's when no game is known.
    pub title: String,
    /// Art for the card and the living background (hero art first).
    pub art: Vec<String>,
    /// Unix seconds you last played it (`None` when it only came from the service's
    /// recently played list).
    pub at: Option<u64>,
}

impl LastPlayed {
    /// "On Living Room · 2 hours ago" or "Xbox Cloud Gaming · yesterday".
    pub fn subtitle(&self, now: u64) -> String {
        let place = match &self.place {
            Place::Console { name, .. } => format!("On {name}"),
            Place::Cloud => "Xbox Cloud Gaming".to_owned(),
        };
        match self.at {
            Some(at) if at > 0 => format!("{place} · {}", ago(at, now)),
            _ => place,
        }
    }
}

/// "just now", "5 minutes ago", "2 hours ago", "yesterday", "3 days ago".
pub fn ago(at: u64, now: u64) -> String {
    let s = now.saturating_sub(at);
    let plural = |n: u64, unit: &str| {
        if n == 1 {
            format!("1 {unit} ago")
        } else {
            format!("{n} {unit}s ago")
        }
    };
    match s {
        0..90 => "just now".to_owned(),
        90..3_600 => plural((s / 60).max(2), "minute"),
        3_600..86_400 => plural(s / 3_600, "hour"),
        86_400..172_800 => "yesterday".to_owned(),
        172_800..1_209_600 => plural(s / 86_400, "day"),
        1_209_600..5_184_000 => plural(s / 604_800, "week"),
        5_184_000..63_072_000 => plural(s / 2_592_000, "month"),
        _ => plural(s / 31_536_000, "year"),
    }
}

/// Hero art for a game card, in order of preference.
pub fn card_art(card: &LibraryCard) -> Vec<String> {
    [
        card.hero_image_url.clone(),
        card.gallery_image_urls.first().cloned().unwrap_or_default(),
        card.art_url.clone(),
        card.poster_image_url.clone(),
    ]
    .into_iter()
    .filter(|u| !u.is_empty())
    .collect()
}

/// A cloud game by its Xbox Live title id.
pub fn card_by_xbox_title<'a>(
    all: &'a [LibraryCard],
    xbox_title_id: &str,
) -> Option<&'a LibraryCard> {
    if xbox_title_id.is_empty() {
        return None;
    }
    all.iter().find(|c| c.xbox_title_id == xbox_title_id)
}

/// Unix seconds of an RFC 3339 time.
fn unix(rfc3339: &str) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .ok()
        .and_then(|t| u64::try_from(t.timestamp()).ok())
}

/// What Home offers to resume: the more recent of the last cloud game played here and
/// the last console streamed, else the first of the service's recently played games.
///
/// A console counts while it still has Remote Play on (or before the console list has
/// loaded, when the saved record is trusted). For a console session the game comes from
/// your title history: the most recent title played between shortly before the session
/// started and shortly after it ended.
pub fn last_played(
    user: &UserData,
    all: &[LibraryCard],
    server_recent: &[LibraryCard],
    consoles: &ConsoleSnapshot,
    titles: &[TitleProgress],
    now: u64,
) -> Option<LastPlayed> {
    let cloud = user
        .history
        .iter()
        .filter(|r| !r.title_id.starts_with("steam:"))
        .max_by_key(|r| r.last_played)
        .and_then(|r| {
            let card = all.iter().find(|c| c.title_id == r.title_id)?;
            Some((r.last_played, card))
        });
    let console = user
        .consoles
        .iter()
        .filter_map(|r| {
            let entry = consoles
                .consoles
                .iter()
                .find(|c| c.server_id == r.server_id);
            match entry {
                Some(c) if c.remote_play => Some((r, c.name.clone(), !c.is_on() && c.can_wake)),
                Some(_) => None,
                None if !consoles.loaded_once => Some((r, r.name.clone(), false)),
                None => None,
            }
        })
        .max_by_key(|(r, ..)| r.last_used);
    match (cloud, console) {
        (Some((at, card)), Some((record, ..))) if at >= record.last_used => {
            Some(cloud_last(card, Some(at)))
        }
        (_, Some((record, name, wake))) => {
            let end = if record.last_ended >= record.last_used {
                record.last_ended
            } else {
                now
            };
            let played = titles
                .iter()
                .filter_map(|t| unix(&t.last_played).map(|at| (at, t)))
                .filter(|(at, _)| *at + 300 >= record.last_used && *at <= end.saturating_add(900))
                .max_by_key(|(at, _)| *at)
                .map(|(_, t)| t);
            let card = played
                .and_then(|t| card_by_xbox_title(all, &t.title_id))
                .cloned();
            let title = match (&card, played) {
                (Some(c), _) => c.name.clone(),
                (None, Some(t)) => t.name.clone(),
                (None, None) => name.clone(),
            };
            let mut art = card.as_ref().map(card_art).unwrap_or_default();
            if let Some(t) = played
                && !t.image_url.is_empty()
            {
                art.push(t.image_url.clone());
            }
            Some(LastPlayed {
                place: Place::Console {
                    server_id: record.server_id.clone(),
                    name,
                    wake,
                },
                card,
                title,
                art,
                at: Some(if record.last_ended >= record.last_used {
                    record.last_ended
                } else {
                    record.last_used
                }),
            })
        }
        (Some((at, card)), None) => Some(cloud_last(card, Some(at))),
        (None, None) => server_recent
            .first()
            .map(|c| all.iter().find(|a| a.title_id == c.title_id).unwrap_or(c))
            .map(|c| cloud_last(c, None)),
    }
}

fn cloud_last(card: &LibraryCard, at: Option<u64>) -> LastPlayed {
    LastPlayed {
        place: Place::Cloud,
        card: Some(card.clone()),
        title: card.name.clone(),
        art: card_art(card),
        at,
    }
}

// ----------------------------------------------------------------------------- connection light

/// The light before you launch: green (go), amber (may stutter), red (expect trouble).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Level {
    #[default]
    Unknown,
    Good,
    Fair,
    Poor,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Health {
    pub level: Level,
    pub text: String,
}

impl Health {
    fn new(level: Level, text: impl Into<String>) -> Self {
        Self {
            level,
            text: text.into(),
        }
    }
}

/// The link this device is on, as far as NexusOS can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// The platform status hasn't been read (yet, or not on this system).
    Unknown,
    Offline,
    Wired,
    WiFi {
        signal: Option<u8>,
    },
}

impl Link {
    /// From the status bar's network reading; `loaded` is whether there is a reading.
    pub fn from_status(loaded: bool, network: Option<&NetworkStatus>) -> Self {
        match (loaded, network) {
            // No reading, or no interface found: say nothing rather than "offline".
            (false, _) | (true, None) => Self::Unknown,
            (true, Some(n)) if !n.connected => Self::Offline,
            (true, Some(n)) if n.wireless => Self::WiFi {
                signal: n.signal_percent,
            },
            (true, Some(_)) => Self::Wired,
        }
    }

    /// From the dashboard's platform status.
    pub fn of(platform: Option<&nexus_platform::status::StatusSnapshot>) -> Self {
        let loaded = platform.is_some_and(|p| p.load_sampled_at.is_some());
        Self::from_status(loaded, platform.and_then(|p| p.network.as_ref()))
    }

    /// The part of a session-health key for this link, `None` when there is no link.
    fn key(self) -> Option<&'static str> {
        match self {
            Self::Wired => Some("wired"),
            Self::WiFi { .. } => Some("wifi"),
            Self::Unknown | Self::Offline => None,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Self::Wired => "a wired connection",
            Self::WiFi { .. } => "Wi-Fi",
            Self::Unknown | Self::Offline => "this connection",
        }
    }
}

/// What a session (or the light) is about: one of your consoles, or the cloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    Console(&'a str),
    Cloud,
}

/// `console:<server id>|wifi`, `cloud|wired`; `None` without a link.
pub fn health_key(target: Target<'_>, link: Link) -> Option<String> {
    let link = link.key()?;
    Some(match target {
        Target::Console(id) => format!("console:{id}|{link}"),
        Target::Cloud => format!("cloud|{link}"),
    })
}

/// Green, amber or red before you play, from what NexusOS knows now (your link, the
/// Wi-Fi signal, whether the Xbox itself is on Wi-Fi) and how your last session to the
/// same place on the same kind of link went.
pub fn connection_health(
    target: Target<'_>,
    console: Option<&ConsoleEntry>,
    link: Link,
    user: &UserData,
    now: u64,
) -> Health {
    match link {
        Link::Offline => return Health::new(Level::Poor, "You're offline"),
        Link::Unknown => return Health::new(Level::Unknown, "Connection not checked"),
        _ => {}
    }
    let mut notes: Vec<(Level, String)> = Vec::new();
    if let Link::WiFi {
        signal: Some(signal),
    } = link
    {
        if signal < 25 {
            notes.push((Level::Poor, "Very weak Wi-Fi signal".into()));
        } else if signal < 45 {
            notes.push((Level::Fair, "Weak Wi-Fi signal".into()));
        }
    }
    if let Some(c) = console {
        if c.wireless_warning {
            notes.push((Level::Fair, "Your Xbox is on Wi-Fi".into()));
        }
        if c.out_of_home_warning {
            notes.push((Level::Fair, "Away from your Xbox's network".into()));
        }
    }
    let past = health_key(target, link)
        .and_then(|k| user.session_health.get(&k).copied())
        .filter(|h| now.saturating_sub(h.at) < HEALTH_MEMORY_SECS);
    if let Some(past) = past {
        let share = past.rough_share();
        if share > 0.35 {
            notes.push((Level::Poor, format!("Choppy last time on {}", link.words())));
        } else if share > 0.12 {
            notes.push((Level::Fair, "A little choppy last time".into()));
        } else if past.seconds >= 120 && !notes.iter().any(|(l, _)| *l == Level::Poor) {
            // A smooth session here outweighs the general warnings.
            return Health::new(Level::Good, format!("Smooth last time on {}", link.words()));
        }
    }
    if let Some((level, text)) = notes.into_iter().max_by_key(|(l, _)| *l) {
        return Health::new(level, text);
    }
    Health::new(
        Level::Good,
        match link {
            Link::Wired => "Good connection · wired",
            _ => "Good connection · Wi-Fi",
        },
    )
}

// ----------------------------------------------------------------------------- session meter

/// Measures one connected session: how long it ran and for how much of it the stream
/// struggled (the same test as the iOS app: lag over 110 ms, jitter over 30 ms, more
/// than 25 packets lost a second, or under 40 fps).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionMeter {
    pub key: String,
    seconds: f64,
    rough: f64,
    last: Option<f64>,
    last_lost: Option<i32>,
}

impl SessionMeter {
    pub fn new(key: String) -> Self {
        Self {
            key,
            ..Self::default()
        }
    }

    /// One reading at `now` (seconds, monotonic). Readings closer than a second apart
    /// are skipped; gaps longer than five seconds count as five.
    pub fn sample(&mut self, now: f64, rtt_ms: f64, jitter_ms: f64, packets_lost: i32, fps: f64) {
        let Some(last) = self.last else {
            self.last = Some(now);
            self.last_lost = Some(packets_lost);
            return;
        };
        let dt = now - last;
        if dt.is_nan() || dt < 1.0 {
            return;
        }
        let dt = dt.min(5.0);
        let lost = self
            .last_lost
            .map(|l| f64::from(packets_lost.saturating_sub(l).max(0)) / dt)
            .unwrap_or(0.0);
        let rough = rtt_ms > 110.0 || jitter_ms > 30.0 || lost > 25.0 || (fps > 0.0 && fps < 40.0);
        self.seconds += dt;
        if rough {
            self.rough += dt;
        }
        self.last = Some(now);
        self.last_lost = Some(packets_lost);
    }

    /// The session's summary, ended at `at` (unix seconds).
    pub fn finish(&self, at: u64) -> SessionHealth {
        SessionHealth {
            seconds: self.seconds.round() as u64,
            rough_seconds: self.rough.round() as u64,
            at,
        }
    }
}

// ----------------------------------------------------------------------------- friends

/// The cloud game a friend is playing, when it's in your library and they're online:
/// what "Play together" starts. NexusOS can't yet join their session directly, so you
/// join them from the Xbox guide once the game is up.
pub fn join_target<'a>(friend: &Friend, all: &'a [LibraryCard]) -> Option<&'a LibraryCard> {
    if !friend.online {
        return None;
    }
    card_by_xbox_title(all, &friend.playing_title_id)
}

/// Home's order: friends you can play with first, then those in a game, then
/// favourites, keeping the service's order otherwise.
pub fn order_friends<'a>(online: Vec<&'a Friend>, all: &[LibraryCard]) -> Vec<&'a Friend> {
    let mut v = online;
    v.sort_by_key(|f| {
        (
            join_target(f, all).is_none(),
            f.playing_title_id.is_empty(),
            !f.favorite,
        )
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_data::{ConsoleRecord, PlayRecord};

    fn card(id: &str, xbox: &str) -> LibraryCard {
        LibraryCard {
            title_id: id.into(),
            name: format!("Game {id}"),
            xbox_title_id: xbox.into(),
            hero_image_url: format!("https://art/{id}.jpg"),
            ..LibraryCard::default()
        }
    }

    fn console(id: &str, power: &str) -> ConsoleEntry {
        ConsoleEntry {
            server_id: id.into(),
            name: "Living Room".into(),
            console_type: "XboxSeriesX".into(),
            power_state: power.into(),
            remote_play: true,
            can_wake: true,
            wireless_warning: false,
            out_of_home_warning: false,
        }
    }

    fn snapshot(list: Vec<ConsoleEntry>) -> ConsoleSnapshot {
        ConsoleSnapshot {
            consoles: list,
            loaded_once: true,
            ..ConsoleSnapshot::default()
        }
    }

    fn user(history: &[(&str, u64)], consoles: &[(&str, u64, u64)]) -> UserData {
        UserData {
            history: history
                .iter()
                .map(|(id, at)| PlayRecord {
                    title_id: (*id).into(),
                    last_played: *at,
                    sessions: 1,
                    seconds_played: 0,
                })
                .collect(),
            consoles: consoles
                .iter()
                .map(|(id, used, ended)| ConsoleRecord {
                    server_id: (*id).into(),
                    name: "Old name".into(),
                    last_used: *used,
                    sessions: 1,
                    last_ended: *ended,
                })
                .collect(),
            ..UserData::default()
        }
    }

    #[test]
    fn ago_reads_naturally() {
        assert_eq!(ago(1_000, 1_030), "just now");
        assert_eq!(ago(1_000, 1_000 + 5 * 60), "5 minutes ago");
        assert_eq!(ago(1_000, 1_000 + 3_600), "1 hour ago");
        assert_eq!(ago(1_000, 1_000 + 7_300), "2 hours ago");
        assert_eq!(ago(1_000, 1_000 + 90_000), "yesterday");
        assert_eq!(ago(1_000, 1_000 + 3 * 86_400), "3 days ago");
        assert_eq!(ago(1_000, 1_000 + 20 * 86_400), "2 weeks ago");
        assert_eq!(ago(1_000, 1_000 + 100 * 86_400), "3 months ago");
        assert_eq!(ago(1_000, 1_000 + 1_128 * 86_400), "3 years ago");
    }

    #[test]
    fn the_more_recent_of_cloud_and_console_wins() {
        let all = vec![card("A", "100"), card("B", "200")];
        let consoles = snapshot(vec![console("F4", "On")]);
        // Cloud later than the console.
        let u = user(&[("A", 2_000)], &[("F4", 1_000, 1_500)]);
        let last = last_played(&u, &all, &[], &consoles, &[], 3_000).unwrap();
        assert_eq!(last.place, Place::Cloud);
        assert_eq!(last.title, "Game A");
        assert_eq!(last.subtitle(2_030), "Xbox Cloud Gaming · just now");
        // Console later: named from the console list, ended time shown.
        let u = user(&[("A", 1_000)], &[("F4", 2_000, 2_600)]);
        let last = last_played(&u, &all, &[], &consoles, &[], 9_000).unwrap();
        assert_eq!(
            last.place,
            Place::Console {
                server_id: "F4".into(),
                name: "Living Room".into(),
                wake: false
            }
        );
        assert_eq!(last.at, Some(2_600));
        assert_eq!(last.title, "Living Room");
    }

    #[test]
    fn console_session_picks_its_game_from_title_history() {
        let all = vec![card("A", "100"), card("B", "200")];
        let consoles = snapshot(vec![console("F4", "ConnectedStandby")]);
        let start = 1_700_000_000u64;
        let u = user(&[], &[("F4", start, start + 3_600)]);
        let rfc = |t: u64| {
            chrono::DateTime::from_timestamp(t as i64, 0)
                .unwrap()
                .to_rfc3339()
        };
        let titles = vec![
            TitleProgress {
                title_id: "200".into(),
                name: "Game B".into(),
                last_played: rfc(start + 3_000),
                ..TitleProgress::default()
            },
            TitleProgress {
                title_id: "100".into(),
                name: "Game A".into(),
                // Played a day earlier: not this session.
                last_played: rfc(start - 86_400),
                ..TitleProgress::default()
            },
        ];
        let last = last_played(&u, &all, &[], &consoles, &titles, start + 4_000).unwrap();
        assert_eq!(last.title, "Game B");
        assert_eq!(last.card.as_ref().unwrap().title_id, "B");
        assert!(matches!(last.place, Place::Console { wake: true, .. }));
    }

    #[test]
    fn a_console_without_remote_play_falls_back_to_the_cloud() {
        let all = vec![card("A", "100")];
        let mut c = console("F4", "On");
        c.remote_play = false;
        let u = user(&[("A", 1_000)], &[("F4", 2_000, 0)]);
        let last = last_played(&u, &all, &[], &snapshot(vec![c]), &[], 3_000).unwrap();
        assert_eq!(last.place, Place::Cloud);
        // Nothing played here: the service's recently played list.
        let last =
            last_played(&UserData::default(), &all, &all, &snapshot(vec![]), &[], 0).unwrap();
        assert_eq!(last.at, None);
        assert_eq!(last.subtitle(10), "Xbox Cloud Gaming");
        assert!(last_played(&UserData::default(), &all, &[], &snapshot(vec![]), &[], 0).is_none());
    }

    #[test]
    fn light_follows_link_console_and_last_session() {
        let mut u = UserData::default();
        let wifi = Link::WiFi { signal: Some(80) };
        let c = console("F4", "On");
        assert_eq!(
            connection_health(Target::Console("F4"), Some(&c), Link::Offline, &u, 0).level,
            Level::Poor
        );
        assert_eq!(
            connection_health(Target::Cloud, None, Link::Unknown, &u, 0).level,
            Level::Unknown
        );
        let h = connection_health(Target::Console("F4"), Some(&c), wifi, &u, 0);
        assert_eq!(
            (h.level, h.text.as_str()),
            (Level::Good, "Good connection · Wi-Fi")
        );
        let weak = Link::WiFi { signal: Some(30) };
        assert_eq!(
            connection_health(Target::Cloud, None, weak, &u, 0).level,
            Level::Fair
        );
        let mut on_wifi = c.clone();
        on_wifi.wireless_warning = true;
        let h = connection_health(Target::Console("F4"), Some(&on_wifi), wifi, &u, 0);
        assert_eq!(
            (h.level, h.text.as_str()),
            (Level::Fair, "Your Xbox is on Wi-Fi")
        );

        // A choppy session on Wi-Fi turns it red, only for that place and link kind.
        let key = health_key(Target::Console("F4"), wifi).unwrap();
        assert_eq!(key, "console:F4|wifi");
        u.record_session_health(
            &key,
            SessionHealth {
                seconds: 600,
                rough_seconds: 300,
                at: 1_000,
            },
        );
        let h = connection_health(Target::Console("F4"), Some(&c), wifi, &u, 2_000);
        assert_eq!(
            (h.level, h.text.as_str()),
            (Level::Poor, "Choppy last time on Wi-Fi")
        );
        assert_eq!(
            connection_health(Target::Console("F4"), Some(&c), Link::Wired, &u, 2_000).level,
            Level::Good
        );
        // A smooth one outweighs the Xbox-on-Wi-Fi warning; old sessions are forgotten.
        u.record_session_health(
            &key,
            SessionHealth {
                seconds: 600,
                rough_seconds: 10,
                at: 1_000,
            },
        );
        let h = connection_health(Target::Console("F4"), Some(&on_wifi), wifi, &u, 2_000);
        assert_eq!(
            (h.level, h.text.as_str()),
            (Level::Good, "Smooth last time on Wi-Fi")
        );
        let later = 1_000 + HEALTH_MEMORY_SECS + 1;
        assert_eq!(
            connection_health(Target::Console("F4"), Some(&on_wifi), wifi, &u, later).level,
            Level::Fair
        );
    }

    #[test]
    fn meter_counts_rough_seconds() {
        let mut m = SessionMeter::new("cloud|wifi".into());
        m.sample(0.0, 30.0, 2.0, 0, 60.0);
        for i in 1..=60 {
            // The last 20 seconds lose lots of packets.
            let lost = if i > 40 { (i - 40) * 100 } else { 0 };
            m.sample(f64::from(i), 30.0, 2.0, lost, 60.0);
        }
        // Half a second later: skipped.
        m.sample(60.5, 500.0, 2.0, 2_000, 60.0);
        let h = m.finish(99);
        assert_eq!((h.seconds, h.rough_seconds, h.at), (60, 20, 99));
        // A long pause counts as five seconds.
        m.sample(100.0, 30.0, 2.0, 2_000, 60.0);
        assert_eq!(m.finish(0).seconds, 65);
    }

    #[test]
    fn friends_you_can_join_come_first() {
        let all = vec![card("A", "100")];
        let friend = |tag: &str, title: &str, online: bool, favorite: bool| Friend {
            xuid: tag.into(),
            gamertag: tag.into(),
            online,
            playing_title_id: title.into(),
            favorite,
            ..Friend::default()
        };
        let idle = friend("idle", "", true, true);
        let other = friend("other", "999", true, false);
        let joinable = friend("join", "100", true, false);
        let offline = friend("off", "100", false, false);
        assert!(join_target(&joinable, &all).is_some());
        assert!(join_target(&offline, &all).is_none());
        assert!(join_target(&other, &all).is_none());
        let order = order_friends(vec![&idle, &other, &joinable], &all);
        let tags: Vec<&str> = order.iter().map(|f| f.gamertag.as_str()).collect();
        assert_eq!(tags, ["join", "other", "idle"]);
    }
}
