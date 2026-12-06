// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Home screen sections: which rails Home shows and in what order.
//!
//! Stored as an ordered list of section ids plus a hidden set. Unknown ids are
//! dropped and missing ones appended, so older or hand-edited settings always yield
//! every known section exactly once.

/// A rail on Home (the greeting and primary actions are always first).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    JumpBackIn,
    FriendsOnline,
    Favourites,
    RecentlyAdded,
}

impl Section {
    pub const ALL: [Self; 4] = [
        Self::JumpBackIn,
        Self::FriendsOnline,
        Self::Favourites,
        Self::RecentlyAdded,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::JumpBackIn => "jump",
            Self::FriendsOnline => "friends",
            Self::Favourites => "favourites",
            Self::RecentlyAdded => "added",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::JumpBackIn => "Jump back in",
            Self::FriendsOnline => "Friends online",
            Self::Favourites => "Favourites",
            Self::RecentlyAdded => "Recently added to Cloud Gaming",
        }
    }
}

pub fn default_order() -> Vec<String> {
    Section::ALL.iter().map(|s| s.id().to_owned()).collect()
}

/// Every known section once, in the stored order (unknown ids dropped, missing ones
/// appended in default order).
pub fn normalized(order: &[String]) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for id in order {
        if let Some(s) = Section::from_id(id)
            && !out.contains(&s)
        {
            out.push(s);
        }
    }
    for s in Section::ALL {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// The sections Home shows, in order.
pub fn visible(order: &[String], hidden: &[String]) -> Vec<Section> {
    normalized(order)
        .into_iter()
        .filter(|s| !hidden.iter().any(|h| h == s.id()))
        .collect()
}

/// `order` with `section` moved one place up (`up`) or down.
pub fn moved(order: &[String], section: Section, up: bool) -> Vec<String> {
    let mut list = normalized(order);
    if let Some(i) = list.iter().position(|s| *s == section) {
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        if let Some(j) = j.filter(|j| *j < list.len()) {
            list.swap(i, j);
        }
    }
    list.iter().map(|s| s.id().to_owned()).collect()
}

/// `hidden` with `section` shown or hidden.
pub fn toggled(hidden: &[String], section: Section) -> Vec<String> {
    let id = section.id();
    if hidden.iter().any(|h| h == id) {
        hidden.iter().filter(|h| *h != id).cloned().collect()
    } else {
        let mut h = hidden.to_vec();
        h.push(id.to_owned());
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn normalizes_unknown_and_missing_sections() {
        let n = normalized(&ids(&["added", "bogus", "added", "jump"]));
        assert_eq!(
            n,
            [
                Section::RecentlyAdded,
                Section::JumpBackIn,
                Section::FriendsOnline,
                Section::Favourites
            ]
        );
    }

    #[test]
    fn move_and_hide() {
        let order = default_order();
        let up = moved(&order, Section::Favourites, true);
        assert_eq!(up, ids(&["jump", "favourites", "friends", "added"]));
        assert_eq!(moved(&up, Section::JumpBackIn, true), up, "top stays top");
        assert_eq!(
            moved(&order, Section::RecentlyAdded, false),
            order,
            "bottom stays bottom"
        );
        let hidden = toggled(&[], Section::FriendsOnline);
        assert_eq!(
            visible(&order, &hidden),
            [
                Section::JumpBackIn,
                Section::Favourites,
                Section::RecentlyAdded
            ]
        );
        assert!(toggled(&hidden, Section::FriendsOnline).is_empty());
    }
}
