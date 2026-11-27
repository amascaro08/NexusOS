//! NexusOS: library providers.
//!
//! The dashboard's library is assembled from providers so other sources (Steam, Epic,
//! GOG, emulators, local installs) can be added later without rebuilding the screens.
//! Each provider reports its games as `LibraryCard`s and the play methods it supports.
//! Only providers backed by real data are registered: today that is Xbox Cloud Gaming.

use nexus_proto::models::LibraryCard;

use crate::state::LibrarySnapshot;
use crate::user_data::UserData;

/// How a game can be started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayMethod {
    XboxCloudGaming,
    /// Reserved for future local providers; never produced today.
    LocalInstall,
}

pub trait LibraryProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn games<'a>(&self, library: &'a LibrarySnapshot) -> Vec<&'a LibraryCard>;
    fn play_methods(&self, card: &LibraryCard) -> Vec<PlayMethod>;
    /// A one-line summary for the Library header.
    fn summary(&self, library: &LibrarySnapshot, user: &UserData) -> String;
}

/// The Xbox Cloud Gaming catalogue for the signed-in account and region.
pub struct XboxCloudProvider;

impl LibraryProvider for XboxCloudProvider {
    fn id(&self) -> &'static str {
        "xcloud"
    }
    fn name(&self) -> &'static str {
        "Xbox Cloud Gaming"
    }
    fn games<'a>(&self, library: &'a LibrarySnapshot) -> Vec<&'a LibraryCard> {
        library.all_items.iter().collect()
    }
    fn play_methods(&self, _card: &LibraryCard) -> Vec<PlayMethod> {
        vec![PlayMethod::XboxCloudGaming]
    }
    fn summary(&self, library: &LibrarySnapshot, user: &UserData) -> String {
        if library.all_items.is_empty() && library.is_loading {
            return "loading…".into();
        }
        format!(
            "{} games · {} favourites · {} played on this device",
            library.all_items.len(),
            user.favorites.len(),
            user.history.len()
        )
    }
}

/// The registered providers, in display order.
pub fn providers() -> Vec<Box<dyn LibraryProvider>> {
    vec![Box::new(XboxCloudProvider)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_provider_lists_catalogue() {
        let lib = LibrarySnapshot {
            all_items: vec![LibraryCard {
                title_id: "T".into(),
                name: "Game".into(),
                ..LibraryCard::default()
            }],
            ..LibrarySnapshot::default()
        };
        let p = XboxCloudProvider;
        assert_eq!(p.games(&lib).len(), 1);
        assert_eq!(
            p.play_methods(&lib.all_items[0]),
            vec![PlayMethod::XboxCloudGaming]
        );
        assert!(p.summary(&lib, &UserData::default()).starts_with("1 games"));
        assert_eq!(providers().len(), 1);
    }
}
