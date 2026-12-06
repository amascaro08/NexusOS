//! NexusOS: read-only Xbox social data — friends with presence and achievements.
//!
//! Uses the same `http://xboxlive.com` web token as [`crate::xbl`]:
//!
//! * Friends and presence: `peoplehub.xboxlive.com/users/me/people/social/decoration/
//!   presencedetail` (contract 5), the list the Xbox app shows.
//! * Recently played titles with achievement progress: `titlehub.xboxlive.com/users/
//!   xuid(<xuid>)/titles/titlehistory/decoration/achievement,image` (contract 2).
//! * Achievements of one title: `achievements.xboxlive.com/users/xuid(<xuid>)/
//!   achievements?titleId=<id>` (contract 2).
//!
//! Nothing is written: no messages, invites or presence changes. Response bodies of
//! failed requests are not surfaced (they can echo identifiers).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::transport::HttpRequest;
use crate::xbl::XboxLiveClient;
use crate::{Error, Result};

pub const FRIENDS_URL: &str =
    "https://peoplehub.xboxlive.com/users/me/people/social/decoration/detail,presencedetail";

/// A friend (someone the user follows) with what they are doing now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Friend {
    pub xuid: String,
    pub gamertag: String,
    pub display_name: String,
    pub gamerpic_url: String,
    pub online: bool,
    /// "Playing Forza Horizon 5", "Online", "Last seen 2h ago: Xbox App" …
    pub presence_text: String,
    /// The title they are playing (Xbox Live title id), when known.
    pub playing_title_id: String,
    pub favorite: bool,
    /// Total Gamerscore (from the `detail` decoration), when shared.
    pub gamerscore: u32,
    /// Profile bio, when shared.
    pub bio: String,
}

/// A recently played title with the user's achievement progress.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleProgress {
    /// Xbox Live title id (decimal).
    pub title_id: String,
    pub name: String,
    pub image_url: String,
    pub current_achievements: u32,
    pub total_achievements: u32,
    pub current_gamerscore: u32,
    pub total_gamerscore: u32,
    /// 0–100.
    pub progress_percent: u32,
    /// RFC 3339.
    pub last_played: String,
}

/// One achievement of a title.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Achievement {
    pub id: String,
    pub name: String,
    /// The unlocked description when unlocked, else the locked one.
    pub description: String,
    pub unlocked: bool,
    pub in_progress: bool,
    /// RFC 3339 when unlocked.
    pub unlocked_at: String,
    pub gamerscore: u32,
    pub secret: bool,
    pub icon_url: String,
}

fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn n(v: &Value) -> u32 {
    match v {
        Value::Number(n) => n.as_u64().unwrap_or(0).min(u64::from(u32::MAX)) as u32,
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// Parses a PeopleHub response. Online friends first, then favourites, then by name.
pub fn parse_friends(value: &Value) -> Vec<Friend> {
    let mut out: Vec<Friend> = value["people"]
        .as_array()
        .map(|people| {
            people
                .iter()
                .map(|p| {
                    let playing = p["presenceDetails"]
                        .as_array()
                        .and_then(|d| {
                            d.iter()
                                .find(|x| x["IsPrimary"].as_bool().unwrap_or(false))
                                .or_else(|| d.first())
                        })
                        .map(|d| s(&d["TitleId"]))
                        .unwrap_or_default();
                    let gamertag = {
                        let modern = s(&p["modernGamertag"]);
                        if modern.is_empty() {
                            s(&p["gamertag"])
                        } else {
                            modern
                        }
                    };
                    Friend {
                        xuid: s(&p["xuid"]),
                        display_name: s(&p["displayName"]),
                        gamerpic_url: s(&p["displayPicRaw"]),
                        online: s(&p["presenceState"]).eq_ignore_ascii_case("Online"),
                        presence_text: s(&p["presenceText"]),
                        playing_title_id: playing,
                        favorite: p["isFavorite"].as_bool().unwrap_or(false),
                        gamerscore: n(&p["gamerScore"]),
                        bio: s(&p["detail"]["bio"]),
                        gamertag,
                    }
                })
                .filter(|f| !f.gamertag.is_empty())
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| {
        b.online
            .cmp(&a.online)
            .then(b.favorite.cmp(&a.favorite))
            .then_with(|| a.gamertag.to_lowercase().cmp(&b.gamertag.to_lowercase()))
    });
    out
}

/// Parses a TitleHub title history. Titles without achievements are skipped.
pub fn parse_title_history(value: &Value) -> Vec<TitleProgress> {
    value["titles"]
        .as_array()
        .map(|titles| {
            titles
                .iter()
                .map(|t| {
                    let a = &t["achievement"];
                    TitleProgress {
                        title_id: s(&t["titleId"]),
                        name: s(&t["name"]),
                        image_url: s(&t["displayImage"]),
                        current_achievements: n(&a["currentAchievements"]),
                        total_achievements: n(&a["totalAchievements"]),
                        current_gamerscore: n(&a["currentGamerscore"]),
                        total_gamerscore: n(&a["totalGamerscore"]),
                        progress_percent: n(&a["progressPercentage"]).min(100),
                        last_played: s(&t["titleHistory"]["lastTimePlayed"]),
                    }
                })
                .filter(|t| !t.title_id.is_empty() && t.total_achievements > 0)
                .collect()
        })
        .unwrap_or_default()
}

/// Parses an achievements list (contract 2). Unlocked first (newest first), then the
/// rest in the title's own order.
pub fn parse_achievements(value: &Value) -> Vec<Achievement> {
    let mut out: Vec<Achievement> = value["achievements"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|a| {
                    let state = s(&a["progressState"]);
                    let unlocked = state.eq_ignore_ascii_case("Achieved");
                    let description = if unlocked {
                        s(&a["description"])
                    } else {
                        let locked = s(&a["lockedDescription"]);
                        if locked.is_empty() {
                            s(&a["description"])
                        } else {
                            locked
                        }
                    };
                    let gamerscore = a["rewards"]
                        .as_array()
                        .and_then(|r| {
                            r.iter()
                                .find(|x| s(&x["type"]).eq_ignore_ascii_case("Gamerscore"))
                        })
                        .map(|x| n(&x["value"]))
                        .unwrap_or(0);
                    let icon_url = a["mediaAssets"]
                        .as_array()
                        .and_then(|m| m.iter().find(|x| s(&x["type"]) == "Icon"))
                        .map(|x| s(&x["url"]))
                        .unwrap_or_default();
                    Achievement {
                        id: s(&a["id"]),
                        name: s(&a["name"]),
                        description,
                        unlocked,
                        in_progress: state.eq_ignore_ascii_case("InProgress"),
                        unlocked_at: if unlocked {
                            s(&a["progression"]["timeUnlocked"])
                        } else {
                            String::new()
                        },
                        gamerscore,
                        secret: a["isSecret"].as_bool().unwrap_or(false),
                        icon_url,
                    }
                })
                .filter(|a| !a.name.is_empty())
                .collect()
        })
        .unwrap_or_default();
    // Stable: keeps the title's order inside each group.
    out.sort_by(|a, b| {
        b.unlocked
            .cmp(&a.unlocked)
            .then_with(|| b.unlocked_at.cmp(&a.unlocked_at))
    });
    out
}

/// One title on a friend's profile, with both players' progress.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comparison {
    pub title_id: String,
    pub name: String,
    pub image_url: String,
    /// The friend's progress (0–100) and Gamerscore in this title.
    pub theirs_percent: u32,
    pub theirs_gamerscore: u32,
    /// Yours, when you have played it too.
    pub mine_percent: Option<u32>,
    pub mine_gamerscore: Option<u32>,
    pub total_gamerscore: u32,
}

/// Lines a friend's recent titles up against yours: titles you both played first (in
/// their order), then the rest of theirs.
pub fn compare(mine: &[TitleProgress], theirs: &[TitleProgress]) -> Vec<Comparison> {
    let mut shared = Vec::new();
    let mut only_theirs = Vec::new();
    for t in theirs {
        let m = mine.iter().find(|m| m.title_id == t.title_id);
        let row = Comparison {
            title_id: t.title_id.clone(),
            name: t.name.clone(),
            image_url: t.image_url.clone(),
            theirs_percent: t.progress_percent,
            theirs_gamerscore: t.current_gamerscore,
            mine_percent: m.map(|m| m.progress_percent),
            mine_gamerscore: m.map(|m| m.current_gamerscore),
            total_gamerscore: t.total_gamerscore,
        };
        if m.is_some() {
            shared.push(row);
        } else {
            only_theirs.push(row);
        }
    }
    shared.extend(only_theirs);
    shared
}

/// A decimal Xbox Live title id or xuid (anything else is refused before it reaches a URL).
fn numeric(id: &str) -> Result<&str> {
    if !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(Error::Auth("invalid Xbox Live identifier".into()))
    }
}

impl XboxLiveClient {
    async fn social_get(
        &self,
        url: String,
        uhs: &str,
        token: &str,
        contract: &str,
    ) -> Result<Value> {
        if token.is_empty() {
            return Err(Error::Auth("Xbox Live web token unavailable".into()));
        }
        let response = self
            .send_checked(HttpRequest {
                method: "GET".into(),
                url,
                headers: vec![
                    ("Authorization".into(), Self::xbl_auth(uhs, token)),
                    ("x-xbl-contract-version".into(), contract.into()),
                    ("Accept".into(), "application/json".into()),
                    ("Accept-Language".into(), "en-US".into()),
                ],
                ..HttpRequest::default()
            })
            .await?;
        Ok(serde_json::from_slice(&response.body)?)
    }

    /// The people the user follows, with presence.
    pub async fn friends(&self, uhs: &str, token: &str) -> Result<Vec<Friend>> {
        let value = self.social_get(FRIENDS_URL.into(), uhs, token, "5").await?;
        Ok(parse_friends(&value))
    }

    /// Recently played titles with achievement progress (most recent first).
    pub async fn title_history(
        &self,
        uhs: &str,
        token: &str,
        xuid: &str,
    ) -> Result<Vec<TitleProgress>> {
        let xuid = numeric(xuid)?;
        let url = format!(
            "https://titlehub.xboxlive.com/users/xuid({xuid})/titles/titlehistory/decoration/achievement,image?maxItems=50"
        );
        let value = self.social_get(url, uhs, token, "2").await?;
        Ok(parse_title_history(&value))
    }

    /// The achievements of one title for the user.
    pub async fn achievements(
        &self,
        uhs: &str,
        token: &str,
        xuid: &str,
        title_id: &str,
    ) -> Result<Vec<Achievement>> {
        let xuid = numeric(xuid)?;
        let title_id = numeric(title_id)?;
        let url = format!(
            "https://achievements.xboxlive.com/users/xuid({xuid})/achievements?titleId={title_id}&maxItems=1000"
        );
        let value = self.social_get(url, uhs, token, "2").await?;
        Ok(parse_achievements(&value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::FakeTransport;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn friends_online_first_with_title() {
        let v = json!({"people": [
            {"xuid": "1", "gamertag": "zed", "presenceState": "Offline",
             "presenceText": "Last seen 2h ago", "isFavorite": true},
            {"xuid": "2", "gamertag": "Old", "modernGamertag": "Ava",
             "presenceState": "Online", "presenceText": "Playing Forza Horizon 5",
             "gamerScore": "12345", "detail": {"bio": "Racing fan"},
             "displayPicRaw": "https://images.example/a.png",
             "presenceDetails": [
                 {"IsPrimary": false, "TitleId": "750323071"},
                 {"IsPrimary": true, "TitleId": "2030093255"}]},
            {"xuid": "3", "gamertag": "bob", "presenceState": "Online"},
            {"xuid": "4", "gamertag": ""}
        ]});
        let f = parse_friends(&v);
        let tags: Vec<&str> = f.iter().map(|f| f.gamertag.as_str()).collect();
        assert_eq!(tags, ["Ava", "bob", "zed"]);
        assert_eq!(f[0].playing_title_id, "2030093255");
        assert_eq!(f[0].gamerscore, 12345);
        assert_eq!(f[0].bio, "Racing fan");
        assert!(f[0].online && !f[2].online && f[2].favorite);
    }

    #[test]
    fn title_history_keeps_titles_with_achievements() {
        let v = json!({"titles": [
            {"titleId": "2030093255", "name": "Forza Horizon 5", "displayImage": "x",
             "achievement": {"currentAchievements": 12, "totalAchievements": 160,
                             "currentGamerscore": 245, "totalGamerscore": 5000,
                             "progressPercentage": 5},
             "titleHistory": {"lastTimePlayed": "2026-12-01T10:00:00Z"}},
            {"titleId": "1", "name": "Some App", "achievement": {"totalAchievements": 0}}
        ]});
        let t = parse_title_history(&v);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].current_gamerscore, 245);
        assert_eq!(t[0].progress_percent, 5);
    }

    #[test]
    fn achievements_unlocked_first_with_gamerscore() {
        let v = json!({"achievements": [
            {"id": "1", "name": "First steps", "progressState": "NotStarted",
             "description": "Done it", "lockedDescription": "Do the thing",
             "rewards": [{"type": "Gamerscore", "value": "10"}]},
            {"id": "2", "name": "Old win", "progressState": "Achieved",
             "description": "Won", "progression": {"timeUnlocked": "2025-01-01T00:00:00Z"},
             "rewards": [{"type": "Gamerscore", "value": "20"}],
             "mediaAssets": [{"type": "Icon", "url": "https://i/2.png"}]},
            {"id": "3", "name": "New win", "progressState": "Achieved",
             "progression": {"timeUnlocked": "2026-06-01T00:00:00Z"}},
            {"id": "4", "name": "Halfway", "progressState": "InProgress", "isSecret": true}
        ]});
        let a = parse_achievements(&v);
        let names: Vec<&str> = a.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["New win", "Old win", "First steps", "Halfway"]);
        assert_eq!(a[1].gamerscore, 20);
        assert_eq!(a[1].icon_url, "https://i/2.png");
        assert_eq!(a[2].description, "Do the thing");
        assert!(a[3].in_progress && a[3].secret);
    }

    #[test]
    fn comparison_puts_shared_titles_first() {
        let t = |id: &str, pct: u32| TitleProgress {
            title_id: id.into(),
            name: id.into(),
            progress_percent: pct,
            current_gamerscore: pct * 10,
            total_gamerscore: 1000,
            ..Default::default()
        };
        let mine = vec![t("2", 40)];
        let theirs = vec![t("1", 10), t("2", 90), t("3", 5)];
        let c = compare(&mine, &theirs);
        let ids: Vec<&str> = c.iter().map(|c| c.title_id.as_str()).collect();
        assert_eq!(ids, ["2", "1", "3"]);
        assert_eq!(c[0].mine_percent, Some(40));
        assert_eq!(c[0].theirs_percent, 90);
        assert_eq!(c[1].mine_percent, None);
    }

    #[test]
    fn identifiers_must_be_numeric() {
        assert!(numeric("2533274800000000").is_ok());
        assert!(numeric("12/../x").is_err());
        assert!(numeric("").is_err());
    }

    #[tokio::test]
    async fn friends_request_uses_contract_five_and_web_token() {
        let transport = Arc::new(FakeTransport::default());
        transport.enqueue_json("peoplehub.xboxlive.com", r#"{"people": []}"#, 200);
        let client = XboxLiveClient::new(transport.clone());
        let friends = client.friends("uhs", "tok").await.unwrap();
        assert!(friends.is_empty());
        let req = transport.requests().pop().unwrap();
        assert!(req.url.starts_with(FRIENDS_URL));
        assert!(
            req.headers
                .iter()
                .any(|(k, v)| k == "x-xbl-contract-version" && v == "5")
        );
        assert!(
            req.headers
                .iter()
                .any(|(k, v)| k == "Authorization" && v == "XBL3.0 x=uhs;tok")
        );
        assert!(client.friends("uhs", "").await.is_err());
    }
}
