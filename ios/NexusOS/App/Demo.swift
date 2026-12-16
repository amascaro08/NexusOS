// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import Foundation

/// Made-up data for design work and CI screenshots, so every screen can be seen without
/// an Xbox account. Turned on with launch arguments:
///
///     -demo YES                      fill the app with demo data
///     -demoTab home|cloud|xbox|social|search
///     -demoScreen detail|consolegame|settings|stream|menu|connecting|signin|splash
///     -demoPad YES                   show the controller focus and button hints
///
/// Nothing here runs in normal use. The art is placeholder photography.
enum Demo {
    static var on: Bool { UserDefaults.standard.bool(forKey: "demo") }
    static var tab: String? { UserDefaults.standard.string(forKey: "demoTab") }
    static var screen: String { UserDefaults.standard.string(forKey: "demoScreen") ?? "" }

    private static func art(_ seed: String, _ w: Int, _ h: Int) -> String {
        "https://picsum.photos/seed/\(seed)/\(w)/\(h)"
    }

    static let gameNames: [(String, String, [String])] = [
        ("Starfall Odyssey", "Lumen Works", ["Action & adventure", "Role playing"]),
        ("Neon Drift", "Apex Garage", ["Racing & flying", "Sports"]),
        ("Hollow Crown", "Ninefold", ["Role playing", "Action & adventure"]),
        ("Tidebreakers", "Saltwater", ["Action & adventure", "Shooter"]),
        ("Pocket Kingdoms", "Little Oak", ["Strategy", "Family & kids"]),
        ("Ironclad Front", "Bastion", ["Shooter", "Strategy"]),
        ("Velvet Run", "Apex Garage", ["Racing & flying"]),
        ("Ember Vale", "Lumen Works", ["Role playing", "Family & kids"]),
        ("Gridlock Arena", "Northpaw", ["Sports", "Shooter"]),
        ("Moonlit Atlas", "Ninefold", ["Action & adventure", "Puzzle & trivia"]),
        ("Rally Hearts", "Saltwater", ["Racing & flying", "Family & kids"]),
        ("Cinder Protocol", "Bastion", ["Shooter", "Action & adventure"]),
        ("Quiet Orchard", "Little Oak", ["Puzzle & trivia", "Family & kids"]),
        ("Skyward Legion", "Northpaw", ["Strategy", "Role playing"]),
        ("Saltmarsh Saga", "Saltwater", ["Role playing", "Puzzle & trivia"]),
    ]

    static func games() -> [Game] {
        gameNames.enumerated().map { i, entry in
            let seed = entry.0.replacingOccurrences(of: " ", with: "")
            let d: [String: Any] = [
                "titleId": "DEMO\(i)",
                "productId": "9DEMO\(i)",
                "xboxTitleId": "\(100_000 + i)",
                "name": entry.0,
                "publisherName": entry.1,
                "developerName": entry.1,
                "releaseDate": "202\(i % 6)-0\(1 + i % 9)-12",
                "shortDescription": "Chart a course across a shattered world, gather a crew and decide what survives the storm.",
                "description": "A sweeping adventure across floating islands. Build your crew, upgrade your ship and uncover the secret of the Starfall. Play solo or with up to three friends in online co-op, with cross-save between console, PC and cloud.",
                "posterImageUrl": art(seed + "p", 600, 900),
                "heroImageUrl": art(seed + "h", 1600, 900),
                "galleryImageUrls": (1...4).map { art(seed + "g\($0)", 1280, 720) },
                "categories": entry.2,
                "attributes": [["localizedName": "Single player"], ["localizedName": "Online co-op"],
                               ["localizedName": "4K Ultra HD"], ["localizedName": "Cloud saves"]],
                "supportedInputTypes": i % 3 == 0 ? ["Controller", "CustomTouchOverlay"] : ["Controller"],
                "isInMru": i < 6,
            ]
            return Game(d)
        }
    }

    static let consoles = [
        Console(id: "demo-x", name: "Living Room", powerState: "On", consoleType: "XboxSeriesX",
                wirelessWarning: false, remoteManagement: true),
        Console(id: "demo-s", name: "Bedroom", powerState: "ConnectedStandby", consoleType: "XboxSeriesS",
                wirelessWarning: true, remoteManagement: true),
    ]

    static func friends() -> [Friend] {
        let people: [(String, Bool, String, Int?)] = [
            ("NightOwl42", true, "Playing Starfall Odyssey", 0),
            ("PixelPilot", true, "Playing Neon Drift", 1),
            ("MossyStone", true, "Home", nil),
            ("CaptainKettle", true, "Playing Hollow Crown", 2),
            ("LunaByte", false, "Last seen 2h ago", nil),
            ("RiverFox", false, "Last seen yesterday", nil),
            ("Quillfeather", false, "Offline", nil),
        ]
        return people.enumerated().map { i, p in
            let d: [String: Any] = [
                "xuid": "demo-f\(i)",
                "gamertag": p.0,
                "gamerpicUrl": art("avatar\(i)", 200, 200),
                "online": p.1,
                "presenceText": p.2,
                "playingTitleId": p.3.map { "\(100_000 + $0)" } ?? "",
                "favorite": i < 2,
                "gamerscore": 12_000 + i * 3_131,
                "bio": i == 0 ? "Co-op any time. Night shifts only." : "",
            ]
            return Friend(d)
        }
    }

    static func titleProgress() -> [TitleProgress] {
        gameNames.prefix(6).enumerated().map { i, entry in
            let seed = entry.0.replacingOccurrences(of: " ", with: "")
            let total = 40 + i * 5
            let achieved = [31, 12, 40, 5, 22, 9][i]
            let d: [String: Any] = [
                "titleId": "\(100_000 + i)",
                "name": entry.0,
                "imageUrl": art(seed + "p", 200, 200),
                "currentAchievements": min(achieved, total),
                "totalAchievements": total,
                "currentGamerscore": min(achieved, total) * 25,
                "totalGamerscore": total * 25,
                "progressPercent": min(100, achieved * 100 / total),
            ]
            return TitleProgress(d)
        }
    }

    static func achievements() -> [Achievement] {
        let names = ["First Light", "Crew Assembled", "Storm Chaser", "Cartographer",
                     "Untouchable", "Deep Diver", "Legend of the Sky", "All Hands"]
        let scores = [10, 15, 20, 25, 50, 30, 100, 40]
        return (0..<8).map { i in
            let d: [String: Any] = [
                "id": "a\(i)",
                "name": names[i],
                "description": "Complete the opening voyage without losing a crew member.",
                "unlocked": i < 4,
                "unlockedAt": i < 4 ? "2026-11-0\(i + 1)T20:00:00Z" : "",
                "gamerscore": scores[i],
                "secret": i == 6,
                "iconUrl": art("ach\(i)", 200, 200),
            ]
            return Achievement(d)
        }
    }

    @MainActor static func load(into model: AppModel) {
        model.auth = screen == "signin" ? .signedOut : .signedIn
        model.games = games()
        model.libraryComplete = true
        model.consoles = consoles
        model.profile = Profile(xuid: "demo", gamertag: "NexusPlayer", displayName: "Nexus Player",
                                picture: art("me", 200, 200))
        model.friends = friends()
        model.titleProgress = titleProgress()
        for t in model.titleProgress { model.achievements[t.id] = achievements() }
        model.favourites = Set(model.games.prefix(4).map(\.id))
        model.network = NetworkCheck(rttMs: 28, jitterMs: 4, interface: "Wi-Fi", checkedAt: .now)
        // The Living Room Xbox has some of the cloud games and one that's console-only.
        var onConsole: [Game] = model.games.prefix(5).map { g in
            Game(installed: ["productId": g.productId, "titleId": g.xboxTitleId, "name": g.name,
                             "publisher": g.publisher, "poster": g.posterArt, "hero": g.backdropArt])
        }
        onConsole.insert(Game(installed: [
            "productId": "9CONSOLE1", "titleId": "200001", "name": "Metro Skyline",
            "publisher": "Harbour Lights", "summary": "An open city, one long night.",
            "poster": art("MetroSkylinep", 600, 900), "hero": art("MetroSkylineh", 1600, 900),
            "categories": ["Action & adventure"],
        ]), at: 0)
        model.installed = ["demo-x": onConsole, "demo-s": Array(onConsole.prefix(3))]
        // Last played two hours ago on the Living Room Xbox, so Home leads with Jump back in.
        model.lastPlayed = LastPlayed(kind: .console, consoleId: "demo-x", consoleName: "Living Room",
                                      game: onConsole[1], title: onConsole[1].name, at: .now.addingTimeInterval(-7_200))
        let game = model.games[0]
        switch screen {
        case "stream", "menu":
            model.streaming = .game(game)
            model.lifecycle = "connected"
            model.stats = StreamStats(bitrateKbps: 18_400, fps: 59.8, rttMs: 31, jitterMs: 3, packetsLost: 0)
        case "connecting":
            model.streaming = .game(game)
            model.lifecycle = "waitingForResources"
            model.queueSeconds = 150
            model.status = "Waiting for a server"
        default:
            break
        }
    }
}
