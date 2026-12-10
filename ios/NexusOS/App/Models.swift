// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import Foundation

/// Small helpers for the engine's JSON dictionaries.
extension Dictionary where Key == String, Value == Any {
    func str(_ key: String, _ alt: String? = nil) -> String {
        (self[key] as? String) ?? alt.flatMap { self[$0] as? String } ?? ""
    }
    func bool(_ key: String, _ alt: String? = nil) -> Bool {
        (self[key] as? Bool) ?? alt.flatMap { self[$0] as? Bool } ?? false
    }
    func int(_ key: String, _ alt: String? = nil) -> Int {
        (self[key] as? NSNumber)?.intValue ?? alt.flatMap { (self[$0] as? NSNumber)?.intValue } ?? 0
    }
    func strings(_ key: String) -> [String] { self[key] as? [String] ?? [] }
}

/// A cloud (xCloud) game with its Game Pass catalog art.
struct Game: Identifiable, Hashable, Codable {
    var id: String            // xCloud title id
    var productId: String
    var xboxTitleId: String
    var name: String
    var publisher: String
    var developer: String
    var releaseDate: String
    var summary: String
    var details: String
    var tile: String
    var poster: String
    var hero: String
    var titledHero: String
    var gallery: [String]
    var categories: [String]
    var features: [String]
    var inputs: [String]
    var recent: Bool

    init(_ d: [String: Any]) {
        id = d.str("titleId")
        productId = d.str("productId")
        xboxTitleId = d.str("xboxTitleId")
        // Without catalog details the engine falls back to the product id; never show it.
        let raw = d.str("name")
        name = raw == productId ? "" : raw
        publisher = d.str("publisherName")
        developer = d.str("developerName")
        releaseDate = d.str("releaseDate")
        summary = d.str("shortDescription")
        details = d.str("description")
        tile = d.str("artUrl")
        poster = d.str("posterImageUrl")
        hero = d.str("heroImageUrl")
        titledHero = d.str("titledHeroUrl")
        gallery = d.strings("galleryImageUrls")
        categories = d.strings("categories")
        features = (d["attributes"] as? [[String: Any]] ?? [])
            .map { $0.str("localizedName", "localized_name") }
            .filter { !$0.isEmpty }
        inputs = d.strings("supportedInputTypes")
        recent = d.bool("isInMru")
    }

    /// The catalog has filled in this game (name and art).
    var resolved: Bool { !name.isEmpty && !posterArt.isEmpty }

    /// Art for a portrait card.
    var posterArt: String { [poster, tile, hero].first { !$0.isEmpty } ?? "" }
    /// Art for a wide banner.
    var bannerArt: String { [titledHero, hero, tile, poster].first { !$0.isEmpty } ?? "" }
    /// Art behind text (no baked-in title).
    var backdropArt: String { [hero, titledHero, tile].first { !$0.isEmpty } ?? "" }

    /// The game ships its own touch layout, so it plays without a controller.
    var touchReady: Bool {
        inputs.contains { $0.localizedCaseInsensitiveContains("touch") }
    }

    var year: String { String(releaseDate.prefix(4)) }

    /// Playable in Xbox Cloud Gaming (console-only games come from a console's list).
    var isCloud: Bool { !id.hasPrefix("console.") }

    /// A game installed on a console (the engine's `installedApps` item).
    init(installed d: [String: Any]) {
        let product = d.str("productId")
        let fields: [String: Any] = [
            "titleId": "console.\(product)",
            "productId": product,
            "xboxTitleId": d.str("titleId"),
            "name": d.str("name"),
            "publisherName": d.str("publisher"),
            "developerName": d.str("developer"),
            "shortDescription": d.str("summary"),
            "description": d.str("description"),
            "posterImageUrl": d.str("poster"),
            "heroImageUrl": d.str("hero"),
            "titledHeroUrl": d.str("titledHero"),
            "categories": d.strings("categories"),
            "isInMru": false,
        ]
        self.init(fields)
    }
}

/// A friend with presence (from the engine's `Friend`, snake_case fields).
struct Friend: Identifiable, Hashable {
    var id: String
    var gamertag: String
    var displayName: String
    var picture: String
    var online: Bool
    var presence: String
    var playingTitleId: String
    var favorite: Bool
    var gamerscore: Int
    var bio: String

    init(_ d: [String: Any]) {
        id = d.str("xuid")
        gamertag = d.str("gamertag")
        displayName = d.str("display_name", "displayName")
        picture = d.str("gamerpic_url", "gamerpicUrl")
        online = d.bool("online")
        presence = d.str("presence_text", "presenceText")
        playingTitleId = d.str("playing_title_id", "playingTitleId")
        favorite = d.bool("favorite")
        gamerscore = d.int("gamerscore")
        bio = d.str("bio")
    }

    var name: String { gamertag.isEmpty ? displayName : gamertag }
}

/// A recently played title and the user's achievement progress in it.
struct TitleProgress: Identifiable, Hashable {
    var id: String
    var name: String
    var image: String
    var achieved: Int
    var total: Int
    var gamerscore: Int
    var totalGamerscore: Int
    var percent: Int
    var lastPlayed: Date?

    init(_ d: [String: Any]) {
        id = d.str("title_id", "titleId")
        name = d.str("name")
        image = d.str("image_url", "imageUrl")
        achieved = d.int("current_achievements", "currentAchievements")
        total = d.int("total_achievements", "totalAchievements")
        gamerscore = d.int("current_gamerscore", "currentGamerscore")
        totalGamerscore = d.int("total_gamerscore", "totalGamerscore")
        percent = d.int("progress_percent", "progressPercent")
        lastPlayed = ISO8601DateFormatter.lenient(d.str("last_played", "lastPlayed"))
    }
}

struct Achievement: Identifiable, Hashable {
    var id: String
    var name: String
    var details: String
    var unlocked: Bool
    var inProgress: Bool
    var unlockedAt: Date?
    var gamerscore: Int
    var secret: Bool
    var icon: String

    init(_ d: [String: Any]) {
        id = d.str("id")
        name = d.str("name")
        details = d.str("description")
        unlocked = d.bool("unlocked")
        inProgress = d.bool("in_progress", "inProgress")
        unlockedAt = ISO8601DateFormatter.lenient(d.str("unlocked_at", "unlockedAt"))
        gamerscore = d.int("gamerscore")
        secret = d.bool("secret")
        icon = d.str("icon_url", "iconUrl")
    }
}

struct Profile: Hashable {
    var xuid = ""
    var gamertag = ""
    var displayName = ""
    var picture = ""
}

extension ISO8601DateFormatter {
    static func lenient(_ text: String) -> Date? {
        guard !text.isEmpty else { return nil }
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = f.date(from: text) { return d }
        f.formatOptions = [.withInternetDateTime]
        return f.date(from: text)
    }
}

/// Store images can be resized by the CDN; asking for the size we draw saves data.
func sizedArt(_ url: String, width: CGFloat) -> URL? {
    guard !url.isEmpty else { return nil }
    var text = url.hasPrefix("//") ? "https:" + url : url
    if text.contains("store-images.s-microsoft.com"), !text.contains("?") {
        text += "?w=\(Int(width * 2))"
    }
    return URL(string: text)
}
