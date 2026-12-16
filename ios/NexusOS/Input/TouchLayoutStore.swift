// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import Foundation

/// The on-screen layouts for each game: built-in presets, Microsoft's official layout
/// for the game being streamed, community layouts made for that game, and the
/// player's own edits.
///
/// Community layouts come from the Better xCloud project (MIT licence), which
/// publishes Touch Adaptation Kit layouts for games that have no official touch
/// support or where players made a better one. They are fetched once per game and
/// cached. Microsoft's own layouts come from the engine while a game streams (it
/// downloads the game's bundle); a game can have several and says which to show.
@MainActor
final class TouchLayoutStore: ObservableObject {
    /// Layouts per game key, once loaded.
    @Published private(set) var layouts: [String: [TouchLayout]] = [:]
    /// Product ids that have a community layout.
    @Published private(set) var communityProducts: Set<String> = []
    @Published private var choices: [String: String]
    /// Microsoft's layouts for the game streaming now, by stream key.
    @Published private(set) var official: [String: OfficialLayouts] = [:]

    /// A game's official layouts: the one shown now and the one it starts with.
    struct OfficialLayouts {
        var layouts: [String: TouchLayout]
        var defaultName: String
        var current: String
        var version: String

        var shown: TouchLayout? { layouts[current] ?? layouts[defaultName] ?? layouts.values.first }
    }

    private static let base = "https://raw.githubusercontent.com/redphx/better-xcloud/gh-pages/touch-layouts/"
    private var loading: Set<String> = []

    init() {
        choices = UserDefaults.standard.dictionary(forKey: "touchLayoutChoice") as? [String: String] ?? [:]
        if let ids = try? Data(contentsOf: Self.cacheURL("ids.json")),
           let list = try? JSONSerialization.jsonObject(with: ids) as? [String] {
            communityProducts = Set(list)
        }
    }

    static func key(for target: StreamTarget) -> String {
        switch target {
        case .console(_, let g?), .game(let g): "game.\(g.id)"
        case .console(_, nil): "console"
        }
    }

    func hasCommunityLayout(_ game: Game) -> Bool { communityProducts.contains(game.productId) }

    /// Everything offered for a game: presets, layouts researched for it, community,
    /// custom. On a console stream the game isn't known, so every researched layout
    /// is offered.
    func available(for key: String, game: Game? = nil) -> [TouchLayout] {
        var list = TouchLayout.builtins
        list += TouchLayout.researched.filter { key == "console" || $0.isMade(for: game) }
        if let official = official[key]?.shown { list.append(official) }
        list += layouts[key, default: []]
        if let custom = custom(for: key) { list.append(custom) }
        return list
    }

    /// The layout in use: the player's choice, else their custom layout, else one
    /// researched for the game, else Microsoft's layout for it, else the game's
    /// community layout, else Standard.
    func active(for key: String, game: Game? = nil) -> TouchLayout {
        let list = available(for: key, game: game)
        if let id = choices[key], let chosen = list.first(where: { $0.id == id }) { return chosen }
        return list.first { $0.source == .custom }
            ?? list.first { $0.source == .researched && $0.isMade(for: game) }
            ?? list.first { $0.source == .official }
            ?? list.first { $0.source == .community }
            ?? .standard
    }

    func choose(_ layout: TouchLayout, for key: String) {
        choices[key] = layout.id
        UserDefaults.standard.set(choices, forKey: "touchLayoutChoice")
    }

    // MARK: Custom layouts

    func custom(for key: String) -> TouchLayout? {
        guard let data = try? Data(contentsOf: Self.customURL(key)) else { return nil }
        return try? JSONDecoder().decode(TouchLayout.self, from: data)
    }

    func saveCustom(_ layout: TouchLayout, for key: String) {
        var copy = layout
        copy.id = "custom.\(key)"
        copy.source = .custom
        if !copy.name.hasPrefix("My ") { copy.name = "My \(layout.name)" }
        if let data = try? JSONEncoder().encode(copy) {
            try? FileManager.default.createDirectory(at: Self.customURL(key).deletingLastPathComponent(),
                                                     withIntermediateDirectories: true)
            try? data.write(to: Self.customURL(key), options: .atomic)
        }
        choose(copy, for: key)
        objectWillChange.send()
    }

    func deleteCustom(for key: String) {
        try? FileManager.default.removeItem(at: Self.customURL(key))
        if choices[key]?.hasPrefix("custom.") == true {
            choices.removeValue(forKey: key)
            UserDefaults.standard.set(choices, forKey: "touchLayoutChoice")
        }
        objectWillChange.send()
    }

    // MARK: Official layouts

    /// The engine's `touchBundle` event for the stream with this key: the game's
    /// layouts with every reference filled in, or none.
    func setOfficial(_ event: [String: Any], for key: String) {
        guard event["ok"] as? Bool == true, let specs = event["layouts"] as? [String: Any] else {
            official.removeValue(forKey: key)
            return
        }
        var layouts: [String: TouchLayout] = [:]
        for (name, value) in specs {
            guard let spec = value as? [String: Any],
                  var layout = TAKImporter.layout(id: "official.\(key)", json: spec) else { continue }
            layout.source = .official
            layout.name = "Xbox touch layout"
            layout.author = "Microsoft"
            layouts[name] = layout
        }
        guard !layouts.isEmpty else {
            official.removeValue(forKey: key)
            return
        }
        let defaultName = event["defaultLayout"] as? String ?? ""
        // A state change resends the layouts: keep showing the one the game picked.
        let current = official[key].map(\.current).flatMap { layouts[$0] == nil ? nil : $0 } ?? defaultName
        official[key] = OfficialLayouts(layouts: layouts, defaultName: defaultName, current: current,
                                        version: event["version"] as? String ?? "")
    }

    func clearOfficial(for key: String) { official.removeValue(forKey: key) }

    /// A game's layout hint: switches between its official layouts (by name, or back
    /// to the first one for "default"). Hiding is the player's call, so it's ignored.
    func applyOfficialHint(action: String, layoutId: String, for key: String) {
        guard var entry = official[key] else { return }
        switch action {
        case "default":
            entry.current = entry.defaultName
        case "show":
            guard let name = entry.layouts.keys.first(where: { $0.caseInsensitiveCompare(layoutId) == .orderedSame })
            else { return }
            entry.current = name
        default:
            return
        }
        if entry.current != official[key]?.current { official[key] = entry }
    }

    // MARK: Community layouts

    /// The list of games with community layouts (refreshed in the background).
    func refreshIndex() {
        Task {
            guard let data = await Self.fetch("ids.json", maxAge: 86_400),
                  let list = try? JSONSerialization.jsonObject(with: data) as? [String] else { return }
            communityProducts = Set(list)
        }
    }

    /// Loads the community layouts for a game (by its Xbox title id).
    func load(for game: Game) {
        let key = "game.\(game.id)"
        guard layouts[key] == nil, !loading.contains(key), !game.xboxTitleId.isEmpty else { return }
        loading.insert(key)
        Task {
            defer { loading.remove(key) }
            guard let data = await Self.fetch("\(game.xboxTitleId).json", maxAge: 7 * 86_400),
                  let info = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                layouts[key] = []
                return
            }
            let preferred = info["default_layout"] as? String
            var result: [TouchLayout] = []
            for file in info["layouts"] as? [String] ?? [] {
                guard let data = await Self.fetch("layouts/\(file).json", maxAge: 7 * 86_400),
                      let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let entries = json["layouts"] as? [String: Any] else { continue }
                for (name, value) in entries.sorted(by: { $0.key < $1.key }) {
                    guard let spec = value as? [String: Any],
                          let layout = TAKImporter.layout(id: "community.\(file).\(name)", json: spec) else { continue }
                    if name == preferred { result.insert(layout, at: 0) } else { result.append(layout) }
                }
            }
            layouts[key] = result
        }
    }

    // MARK: Files

    private static func cacheURL(_ name: String) -> URL {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("touch-layouts", isDirectory: true)
            .appendingPathComponent(name.replacingOccurrences(of: "/", with: "_"))
    }

    private static func customURL(_ key: String) -> URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("touch-layouts", isDirectory: true)
            .appendingPathComponent("\(key).json")
    }

    /// A cached copy when it is fresh enough, else the network (falling back to any
    /// cached copy when offline).
    private static func fetch(_ path: String, maxAge: TimeInterval) async -> Data? {
        let file = cacheURL(path)
        let cached = try? Data(contentsOf: file)
        if let cached,
           let date = (try? file.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate,
           Date().timeIntervalSince(date) < maxAge {
            return cached
        }
        guard let url = URL(string: base + path) else { return cached }
        do {
            let (data, response) = try await URLSession.shared.data(from: url)
            guard (response as? HTTPURLResponse)?.statusCode == 200 else {
                return (response as? HTTPURLResponse)?.statusCode == 404 ? nil : cached
            }
            try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(),
                                                     withIntermediateDirectories: true)
            try? data.write(to: file, options: .atomic)
            return data
        } catch {
            return cached
        }
    }
}
