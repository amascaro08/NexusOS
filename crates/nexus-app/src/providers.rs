// NexusOS — GPL-3.0-only.
//! Real source catalogues stay separate; equal display names do not merge editions.
use crate::{state::LibrarySnapshot, steam_library::Catalog, user_data::UserData};
use nexus_proto::models::LibraryCard;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayMethod {
    XboxCloudGaming,
    LocalInstall,
}
pub struct Catalogs<'a> {
    pub cloud: &'a LibrarySnapshot,
    pub steam: Option<&'a Catalog>,
}
pub trait LibraryProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn games<'a>(&self, catalogs: &Catalogs<'a>) -> Vec<&'a LibraryCard>;
    fn play_methods(&self, card: &LibraryCard) -> Vec<PlayMethod>;
    fn summary(&self, catalogs: &Catalogs<'_>, user: &UserData) -> String;
}
pub struct XboxCloudProvider;
impl LibraryProvider for XboxCloudProvider {
    fn id(&self) -> &'static str {
        "xcloud"
    }
    fn name(&self) -> &'static str {
        "Xbox Cloud Gaming"
    }
    fn games<'a>(&self, catalogs: &Catalogs<'a>) -> Vec<&'a LibraryCard> {
        catalogs.cloud.all_items.iter().collect()
    }
    fn play_methods(&self, card: &LibraryCard) -> Vec<PlayMethod> {
        if crate::steam_library::app_id(&card.title_id).is_some() {
            Vec::new()
        } else {
            vec![PlayMethod::XboxCloudGaming]
        }
    }
    fn summary(&self, catalogs: &Catalogs<'_>, user: &UserData) -> String {
        let library = catalogs.cloud;
        if library.all_items.is_empty() && library.is_loading {
            return "loading…".into();
        }
        let favourites = library
            .all_items
            .iter()
            .filter(|card| user.is_favorite(&card.title_id))
            .count();
        format!(
            "{} games · {} favourites · {} cloud launch records on this device",
            library.all_items.len(),
            favourites,
            user.history
                .iter()
                .filter(|r| crate::steam_library::app_id(&r.title_id).is_none())
                .count()
        )
    }
}
pub struct SteamProvider {
    pub launch_available: bool,
}
impl LibraryProvider for SteamProvider {
    fn id(&self) -> &'static str {
        "steam"
    }
    fn name(&self) -> &'static str {
        "Steam · installed apps (experimental)"
    }
    fn games<'a>(&self, catalogs: &Catalogs<'a>) -> Vec<&'a LibraryCard> {
        catalogs.steam.map_or_else(Vec::new, |steam| {
            steam.games.iter().map(|game| &game.card).collect()
        })
    }
    fn play_methods(&self, card: &LibraryCard) -> Vec<PlayMethod> {
        if self.launch_available && crate::steam_library::app_id(&card.title_id).is_some() {
            vec![PlayMethod::LocalInstall]
        } else {
            Vec::new()
        }
    }
    fn summary(&self, catalogs: &Catalogs<'_>, _: &UserData) -> String {
        catalogs.steam.map_or_else(
            || "not scanned".into(),
            |steam| {
                format!(
                    "{} reported apps · {} libraries scanned{}",
                    steam.games.len(),
                    steam.libraries,
                    if steam.truncated {
                        " · scan limited"
                    } else {
                        ""
                    }
                )
            },
        )
    }
}
pub fn providers() -> Vec<Box<dyn LibraryProvider>> {
    registered(false, false)
}
pub fn registered(steam_enabled: bool, steam_launch: bool) -> Vec<Box<dyn LibraryProvider>> {
    let mut providers: Vec<Box<dyn LibraryProvider>> = vec![Box::new(XboxCloudProvider)];
    if steam_enabled {
        providers.push(Box::new(SteamProvider {
            launch_available: steam_launch,
        }));
    }
    providers
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cloud_and_local_catalogues_and_launch_methods_do_not_merge_by_name() {
        let lib = LibrarySnapshot {
            all_items: vec![LibraryCard {
                title_id: "T".into(),
                name: "Game".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let local = LibraryCard {
            title_id: "steam:10".into(),
            name: "Game".into(),
            ..Default::default()
        };
        let catalogs = Catalogs {
            cloud: &lib,
            steam: None,
        };
        let cloud = XboxCloudProvider;
        assert_eq!(cloud.games(&catalogs).len(), 1);
        assert_eq!(
            cloud.play_methods(&lib.all_items[0]),
            vec![PlayMethod::XboxCloudGaming]
        );
        assert!(cloud.play_methods(&local).is_empty());
        let steam = SteamProvider {
            launch_available: true,
        };
        assert_eq!(steam.play_methods(&local), vec![PlayMethod::LocalInstall]);
        assert!(steam.play_methods(&lib.all_items[0]).is_empty());
        assert!(
            SteamProvider {
                launch_available: false
            }
            .play_methods(&local)
            .is_empty()
        );
        assert_eq!(providers().len(), 1);
        assert_eq!(registered(true, false).len(), 2);
    }
}
