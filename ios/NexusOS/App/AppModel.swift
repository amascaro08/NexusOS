// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import AVFoundation
import Network
import Photos
import SwiftUI
import UIKit

struct Console: Identifiable, Equatable, Hashable {
    let id: String
    let name: String
    var powerState: String
    let consoleType: String
    let wirelessWarning: Bool
    let remoteManagement: Bool

    var isOn: Bool { powerState == "On" }
    var isAsleep: Bool { powerState == "ConnectedStandby" }
    var canPlay: Bool { isOn || isAsleep }
    var canWake: Bool { !isOn && remoteManagement }

    var typeLabel: String {
        switch consoleType {
        case "XboxSeriesX": "Xbox Series X"
        case "XboxSeriesS": "Xbox Series S"
        case "XboxOneX": "Xbox One X"
        case "XboxOneS": "Xbox One S"
        case "XboxOne": "Xbox One"
        default: consoleType.isEmpty ? "Xbox" : consoleType
        }
    }

    var powerLabel: String {
        switch powerState {
        case "On": "On"
        case "ConnectedStandby": "Asleep"
        case "Off": "Off"
        default: powerState.isEmpty ? "Unknown" : powerState
        }
    }

    var symbol: String { consoleType.hasPrefix("XboxSeries") ? "xbox.logo" : "gamecontroller.fill" }
}

/// What is on screen in the player: a console (Remote Play) or a cloud game.
enum StreamTarget: Identifiable, Hashable {
    case console(Console)
    case game(Game)

    var id: String {
        switch self {
        case .console(let c): "console-\(c.id)"
        case .game(let g): "game-\(g.id)"
        }
    }

    var title: String {
        switch self {
        case .console(let c): c.name
        case .game(let g): g.name
        }
    }

    var backdrop: String {
        if case .game(let g) = self { return g.backdropArt }
        return ""
    }

    var isCloud: Bool {
        if case .game = self { return true }
        return false
    }
}

/// A short message over the stream or the dashboard (achievement unlocked, screenshot
/// saved, low controller battery).
struct Toast: Identifiable, Equatable {
    let id = UUID()
    var icon: String
    var title: String
    var detail = ""
    var image = ""
}

/// The result of the pre-launch connection check.
struct NetworkCheck: Equatable {
    enum Quality { case good, fair, poor, offline }
    var rttMs = 0.0
    var jitterMs = 0.0
    var interface = ""
    var constrained = false
    var checkedAt = Date.distantPast

    var quality: Quality {
        if interface == "offline" { return .offline }
        if rttMs == 0 { return .fair }
        if rttMs < 60 && jitterMs < 15 { return .good }
        if rttMs < 120 && jitterMs < 35 { return .fair }
        return .poor
    }

    var summary: String {
        switch quality {
        case .offline: return "You're offline"
        case .good: return "Great connection · \(Int(rttMs)) ms"
        case .fair: return rttMs == 0 ? "Checking connection…" : "OK connection · \(Int(rttMs)) ms"
        case .poor: return "Weak connection · \(Int(rttMs)) ms — expect lag"
        }
    }
}

struct StreamStats: Equatable {
    var bitrateKbps = 0
    var fps = 0.0
    var rttMs = 0.0
    var jitterMs = 0.0
    var packetsLost = 0
}

enum TouchControlsMode: String, Codable, CaseIterable, Identifiable {
    case automatic, always, off
    var id: String { rawValue }
    var label: String {
        switch self {
        case .automatic: "When no controller is connected"
        case .always: "Always"
        case .off: "Off"
        }
    }
}

/// Preferences, kept in UserDefaults.
struct StreamPrefs: Codable, Equatable {
    var resolution = "p1080"
    var bitrateKbps = 0
    var highProfile = false
    var fastLocalRecovery = false
    var showStats = false
    var getReady = true
    var hapticFeedback = true
    var touchControls = TouchControlsMode.automatic
    var touchOpacity = 0.55
    var touchScale = 1.0
    var foldSplit = true
    var ownedOnly = true
    var gyroMode = GyroMode.off
    var gyroSensitivity = 1.0
    var invertGyroY = false
    var invertGyroX = false
    var lookSensitivity = 1.0
    var rumbleController = true
    var rumblePhone = true
    var remap: [String: String] = [:]
    var achievementToasts = true

    init() {}
    init(from decoder: Decoder) throws {
        // Tolerates older saved preferences that lack newer keys.
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let d = StreamPrefs()
        resolution = (try? c.decode(String.self, forKey: .resolution)) ?? d.resolution
        bitrateKbps = (try? c.decode(Int.self, forKey: .bitrateKbps)) ?? d.bitrateKbps
        highProfile = (try? c.decode(Bool.self, forKey: .highProfile)) ?? d.highProfile
        fastLocalRecovery = (try? c.decode(Bool.self, forKey: .fastLocalRecovery)) ?? d.fastLocalRecovery
        showStats = (try? c.decode(Bool.self, forKey: .showStats)) ?? d.showStats
        getReady = (try? c.decode(Bool.self, forKey: .getReady)) ?? d.getReady
        hapticFeedback = (try? c.decode(Bool.self, forKey: .hapticFeedback)) ?? d.hapticFeedback
        touchControls = (try? c.decode(TouchControlsMode.self, forKey: .touchControls)) ?? d.touchControls
        touchOpacity = (try? c.decode(Double.self, forKey: .touchOpacity)) ?? d.touchOpacity
        touchScale = (try? c.decode(Double.self, forKey: .touchScale)) ?? d.touchScale
        foldSplit = (try? c.decode(Bool.self, forKey: .foldSplit)) ?? d.foldSplit
        ownedOnly = (try? c.decode(Bool.self, forKey: .ownedOnly)) ?? d.ownedOnly
        gyroMode = (try? c.decode(GyroMode.self, forKey: .gyroMode)) ?? d.gyroMode
        gyroSensitivity = (try? c.decode(Double.self, forKey: .gyroSensitivity)) ?? d.gyroSensitivity
        invertGyroY = (try? c.decode(Bool.self, forKey: .invertGyroY)) ?? d.invertGyroY
        invertGyroX = (try? c.decode(Bool.self, forKey: .invertGyroX)) ?? d.invertGyroX
        lookSensitivity = (try? c.decode(Double.self, forKey: .lookSensitivity)) ?? d.lookSensitivity
        rumbleController = (try? c.decode(Bool.self, forKey: .rumbleController)) ?? d.rumbleController
        rumblePhone = (try? c.decode(Bool.self, forKey: .rumblePhone)) ?? d.rumblePhone
        remap = (try? c.decode([String: String].self, forKey: .remap)) ?? d.remap
        achievementToasts = (try? c.decode(Bool.self, forKey: .achievementToasts)) ?? d.achievementToasts
    }

    /// One-tap picture presets for the in-stream menu.
    enum Quality: String, CaseIterable, Identifiable {
        case saver, balanced, best
        var id: String { rawValue }
        var label: String {
            switch self {
            case .saver: "Battery saver"
            case .balanced: "Balanced"
            case .best: "Best picture"
            }
        }
        var detail: String {
            switch self {
            case .saver: "720p, 8 Mbps"
            case .balanced: "1080p, automatic bitrate"
            case .best: "Highest resolution, high-quality profile"
            }
        }
    }

    var quality: Quality {
        if resolution == "p720" { return .saver }
        if highProfile || resolution == "p1440" { return .best }
        return .balanced
    }

    mutating func apply(_ q: Quality, wide: Bool) {
        switch q {
        case .saver: resolution = "p720"; bitrateKbps = 8_000; highProfile = false
        case .balanced: resolution = "p1080"; bitrateKbps = 0; highProfile = false
        case .best: resolution = wide ? "p1440" : "p1080"; bitrateKbps = 0; highProfile = true
        }
    }
}

@MainActor
final class AppModel: ObservableObject {
    enum Auth: Equatable {
        case unknown
        case signedOut
        case code(String, URL?)
        case working
        case signedIn
    }

    @Published var auth: Auth = .unknown
    @Published var remotePlayAvailable = true
    @Published var cloudAvailable = true
    @Published var consoles: [Console] = []
    @Published var loadingConsoles = false
    @Published var waking: Set<String> = []
    @Published var lastError: String?

    // Cloud library
    @Published var games: [Game] = []
    @Published var libraryLoading = false
    @Published var libraryComplete = false
    @Published var favourites: Set<String> = []
    /// Game logos from the Microsoft Store, by title id ("" = the store has none).
    @Published var logos: [String: String] = [:]

    // Social
    @Published var profile = Profile()
    @Published var friends: [Friend] = []
    @Published var titleProgress: [TitleProgress] = []
    @Published var achievements: [String: [Achievement]] = [:]

    // Stream
    @Published var streaming: StreamTarget?
    @Published var lifecycle = "idle"
    @Published var status = ""
    @Published var streamError = ""
    @Published var stats = StreamStats()
    @Published var videoSize: CGSize = .zero
    /// Estimated wait in the cloud queue (seconds), while waiting.
    @Published var queueSeconds = 0
    /// The player is shrunk to a corner while browsing.
    @Published var minimized = false
    /// An external display (or AirPlay) is showing the stream.
    @Published var externalDisplay = false
    @Published var toast: Toast?
    @Published var network = NetworkCheck()
    /// A stream that dropped unexpectedly, offered for reconnecting.
    @Published var dropped: (target: StreamTarget, at: Date)?
    @Published var prefs: StreamPrefs {
        didSet { if prefs != oldValue { savePrefs(previous: oldValue) } }
    }

    let renderer = H264Renderer()
    let controllers = ControllerInput()
    let touchLayouts = TouchLayoutStore()
    private let rumble = Rumble()
    private var engine: NexusEngine?
    private var userStopped = false
    private var achievementWatch: (titleId: String, unlocked: Set<String>?)?
    private var achievementTask: Task<Void, Never>?
    private var toastTask: Task<Void, Never>?
    private let pathMonitor = NWPathMonitor()
    private var warnedBattery: Set<String> = []

    /// The app's model, for scenes SwiftUI doesn't create (the external display).
    static weak var shared: AppModel?

    var connected: Bool { lifecycle == "connected" }
    var engineVersion: String { NexusEngine.version }

    init() {
        if let data = UserDefaults.standard.data(forKey: "streamPrefs"),
           let saved = try? JSONDecoder().decode(StreamPrefs.self, from: data) {
            prefs = saved
        } else {
            var defaults = StreamPrefs()
            if UIDevice.current.userInterfaceIdiom == .pad { defaults.bitrateKbps = 30_000 }
            prefs = defaults
        }
        favourites = Set(UserDefaults.standard.stringArray(forKey: "favourites") ?? [])
        logos = UserDefaults.standard.dictionary(forKey: "gameLogos") as? [String: String] ?? [:]
        games = Self.loadLibraryCache()
        let engine = NexusEngine(video: renderer) { [weak self] event in
            Task { @MainActor in self?.handle(event) }
        }
        // Demo mode (design work, CI screenshots) never talks to Xbox.
        self.engine = Demo.on ? nil : engine
        renderer.onNeedsKeyframe = { [weak engine] in engine?.send(["cmd": "videoRecovery"]) }
        controllers.engine = self.engine
        applyPrefs()
        if Demo.on {
            Demo.load(into: self)
        } else {
            engine.send(["cmd": "restore"])
        }
        Self.shared = self
        touchLayouts.refreshIndex()
        pathMonitor.pathUpdateHandler = { [weak self] path in
            let kind = path.status != .satisfied ? "offline"
                : path.usesInterfaceType(.wifi) ? "Wi-Fi"
                : path.usesInterfaceType(.cellular) ? "Cellular"
                : path.usesInterfaceType(.wiredEthernet) ? "Ethernet" : "Network"
            let constrained = path.isConstrained
            Task { @MainActor in
                self?.network.interface = kind
                self?.network.constrained = constrained
            }
        }
        pathMonitor.start(queue: .global(qos: .utility))
    }

    // MARK: - Derived lists

    var recentGames: [Game] { games.filter(\.recent) }
    var favouriteGames: [Game] { games.filter { favourites.contains($0.id) } }
    var onlineFriends: [Friend] { friends.filter(\.online) }

    var categories: [String] {
        var counts: [String: Int] = [:]
        for g in games { for c in g.categories { counts[c, default: 0] += 1 } }
        return counts.filter { $0.value >= 3 }.sorted { $0.value > $1.value }.map(\.key)
    }

    func game(xboxTitleId: String) -> Game? {
        guard !xboxTitleId.isEmpty else { return nil }
        return games.first { $0.xboxTitleId == xboxTitleId }
    }

    func isFavourite(_ game: Game) -> Bool { favourites.contains(game.id) }

    func toggleFavourite(_ game: Game) {
        if favourites.contains(game.id) { favourites.remove(game.id) } else { favourites.insert(game.id) }
        UserDefaults.standard.set(Array(favourites), forKey: "favourites")
        tap(.light)
    }

    // MARK: - Commands

    func signIn() {
        auth = .working
        engine?.send(["cmd": "signIn"])
    }

    func cancelSignIn() { engine?.send(["cmd": "cancelSignIn"]) }

    func signOut() {
        stop()
        engine?.send(["cmd": "signOut"])
        games = []
        friends = []
        titleProgress = []
        achievements = [:]
        profile = Profile()
        try? FileManager.default.removeItem(at: Self.libraryCacheURL)
    }

    func refreshAll() {
        refreshConsoles()
        refreshLibrary()
        refreshSocial()
    }

    func refreshConsoles() {
        guard auth == .signedIn else { return }
        loadingConsoles = true
        engine?.send(["cmd": "consoles"])
    }

    func refreshLibrary() {
        guard auth == .signedIn, !libraryLoading else { return }
        libraryLoading = true
        engine?.send(["cmd": "library", "licensedOnly": prefs.ownedOnly])
    }

    func refreshSocial() {
        guard auth == .signedIn else { return }
        engine?.send(["cmd": "profile"])
        engine?.send(["cmd": "friends"])
    }

    func loadAchievements(for titleId: String) {
        engine?.send(["cmd": "achievements", "titleId": titleId])
    }

    func wake(_ console: Console) {
        waking.insert(console.id)
        tap(.medium)
        engine?.send(["cmd": "power", "consoleId": console.id, "on": true])
    }

    func turnOff(_ console: Console) {
        engine?.send(["cmd": "power", "consoleId": console.id, "on": false])
    }

    /// When the console list is on screen: connect early so Play starts sooner.
    func getReady() {
        guard prefs.getReady, streaming == nil, consoles.contains(where: \.canPlay) else { return }
        engine?.send(["cmd": "prewarm"])
    }

    func play(_ console: Console) {
        begin(.console(console))
        engine?.send(["cmd": "startHome", "serverId": console.id, "name": console.name])
    }

    /// Fetches the game's logo once (used by the connecting screen).
    func fetchLogo(_ game: Game) {
        guard logos[game.id] == nil, !game.productId.isEmpty else { return }
        engine?.send(["cmd": "gameLogo", "productId": game.productId, "titleId": game.id])
    }

    /// Measures the round trip to the streaming service (at most once a minute).
    func checkNetwork() {
        guard auth == .signedIn, Date().timeIntervalSince(network.checkedAt) > 60 else { return }
        network.checkedAt = Date()
        engine?.send(["cmd": "networkCheck"])
    }

    func play(_ game: Game) {
        fetchLogo(game)
        touchLayouts.load(for: game)
        begin(.game(game))
        engine?.send(["cmd": "startCloud", "titleId": game.id, "name": game.name, "hero": game.backdropArt])
    }

    /// Starts the last stream again (after a drop, or to apply new picture settings).
    func reconnect(_ target: StreamTarget) {
        dropped = nil
        if streaming != nil { stop() }
        Task {
            try? await Task.sleep(for: .milliseconds(600))
            switch target {
            case .console(let c): play(c)
            case .game(let g): play(g)
            }
        }
    }

    private func begin(_ target: StreamTarget) {
        guard streaming == nil else { return }
        dropped = nil
        userStopped = false
        minimized = false
        queueSeconds = 0
        tap(.medium)
        configureAudioSession()
        renderer.reset()
        stats = StreamStats()
        streamError = ""
        status = "Starting…"
        lifecycle = "startingSession"
        streaming = target
        UIApplication.shared.isIdleTimerDisabled = true
        controllers.start()
        controllers.recenterGyro()
        applyPrefs()
        if case .game(let g) = target, !g.xboxTitleId.isEmpty, prefs.achievementToasts {
            achievementWatch = (g.xboxTitleId, nil)
        }
    }

    func stop() {
        guard streaming != nil else { return }
        userStopped = true
        engine?.send(["cmd": "stop"])
        controllers.stop()
        rumble.stopAll()
        achievementTask?.cancel()
        achievementWatch = nil
        minimized = false
        renderer.reset()
        UIApplication.shared.isIdleTimerDisabled = false
        streaming = nil
        // Progress may have changed while playing.
        if auth == .signedIn { engine?.send(["cmd": "titleHistory"]) }
    }

    func applyPrefs() {
        controllers.tuning = InputTuning(gyroMode: prefs.gyroMode, gyroSensitivity: Float(prefs.gyroSensitivity),
                                         invertGyroY: prefs.invertGyroY, invertGyroX: prefs.invertGyroX,
                                         lookSensitivity: Float(prefs.lookSensitivity),
                                         remap: prefs.remap)
        rumble.controllers = prefs.rumbleController
        rumble.phoneFallback = prefs.rumblePhone
        engine?.send([
            "cmd": "settings",
            "resolution": prefs.resolution,
            "bitrateKbps": prefs.bitrateKbps,
            "highProfile": prefs.highProfile,
            "fastLocalRecovery": prefs.fastLocalRecovery,
        ])
    }

    private func savePrefs(previous: StreamPrefs) {
        if prefs.gyroMode != previous.gyroMode { controllers.recenterGyro() }
        if let data = try? JSONEncoder().encode(prefs) {
            UserDefaults.standard.set(data, forKey: "streamPrefs")
        }
        applyPrefs()
        if prefs.ownedOnly != previous.ownedOnly {
            libraryLoading = false
            refreshLibrary()
        }
    }

    // MARK: - Toasts, screenshots, achievements

    func show(_ toast: Toast, seconds: Double = 3.5) {
        self.toast = toast
        toastTask?.cancel()
        toastTask = Task {
            try? await Task.sleep(for: .seconds(seconds))
            if !Task.isCancelled, self.toast?.id == toast.id { self.toast = nil }
        }
    }

    /// Saves a still of the stream to Photos.
    func screenshot() {
        renderer.capture { [weak self] image in
            guard let self else { return }
            guard let image else {
                show(Toast(icon: "camera.badge.ellipsis", title: "Couldn't take a screenshot"))
                return
            }
            let ui = UIImage(cgImage: image)
            PHPhotoLibrary.requestAuthorization(for: .addOnly) { status in
                guard status == .authorized || status == .limited else {
                    Task { @MainActor in
                        self.show(Toast(icon: "photo.badge.exclamationmark", title: "Allow Photos access to save screenshots"))
                    }
                    return
                }
                PHPhotoLibrary.shared().performChanges {
                    PHAssetChangeRequest.creationRequestForAsset(from: ui)
                } completionHandler: { ok, _ in
                    Task { @MainActor in
                        self.show(Toast(icon: ok ? "camera.fill" : "exclamationmark.triangle",
                                        title: ok ? "Screenshot saved to Photos" : "Couldn't save the screenshot"))
                    }
                }
            }
            if prefs.hapticFeedback { UIImpactFeedbackGenerator(style: .rigid).impactOccurred() }
        }
    }

    /// While a cloud game plays: check its achievements every minute and announce
    /// new unlocks.
    private func watchAchievements() {
        guard let watch = achievementWatch else { return }
        achievementTask?.cancel()
        achievementTask = Task {
            while !Task.isCancelled, achievementWatch?.titleId == watch.titleId {
                loadAchievements(for: watch.titleId)
                try? await Task.sleep(for: .seconds(60))
            }
        }
    }

    private func checkUnlocks(titleId: String, items: [Achievement]) {
        guard var watch = achievementWatch, watch.titleId == titleId else { return }
        let now = Set(items.filter(\.unlocked).map(\.id))
        if let before = watch.unlocked {
            for a in items where a.unlocked && !before.contains(a.id) {
                show(Toast(icon: "trophy.fill", title: "Achievement unlocked",
                           detail: "\(a.name) · \(a.gamerscore) G", image: a.icon), seconds: 5)
                if prefs.hapticFeedback { UINotificationFeedbackGenerator().notificationOccurred(.success) }
            }
        }
        watch.unlocked = now
        achievementWatch = watch
    }

    private func checkBatteries() {
        for pad in controllers.pads {
            guard let level = pad.battery, level < 0.15, !pad.charging, !warnedBattery.contains(pad.name) else { continue }
            warnedBattery.insert(pad.name)
            show(Toast(icon: "battery.25", title: "\(pad.name) battery low", detail: "\(Int(level * 100))% left"))
        }
    }

    func tap(_ style: UIImpactFeedbackGenerator.FeedbackStyle) {
        if prefs.hapticFeedback { UIImpactFeedbackGenerator(style: style).impactOccurred() }
    }

    private func configureAudioSession() {
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, mode: .moviePlayback, options: [.mixWithOthers])
        try? session.setPreferredIOBufferDuration(0.005)
        try? session.setActive(true)
    }

    // MARK: - Library cache

    nonisolated private static var libraryCacheURL: URL {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("library-v1.json")
    }

    nonisolated private static func loadLibraryCache() -> [Game] {
        guard let data = try? Data(contentsOf: libraryCacheURL) else { return [] }
        return (try? JSONDecoder().decode([Game].self, from: data)) ?? []
    }

    private func saveLibraryCache() {
        let games = self.games
        Task.detached(priority: .background) {
            if let data = try? JSONEncoder().encode(games) {
                try? data.write(to: Self.libraryCacheURL, options: .atomic)
            }
        }
    }

    // MARK: - Engine events

    private func handle(_ event: [String: Any]) {
        switch event.str("type") {
        case "signedOut":
            auth = .signedOut
            consoles = []
        case "restoring":
            auth = .working
        case "deviceCode":
            let link = [event.str("verificationUriComplete"), event.str("verificationUri")]
                .first { !$0.isEmpty } ?? "https://microsoft.com/link"
            auth = .code(event.str("userCode"), URL(string: link))
        case "signedIn":
            auth = .signedIn
            remotePlayAvailable = event["remotePlay"] as? Bool ?? true
            cloudAvailable = event["cloud"] as? Bool ?? true
            lastError = nil
            refreshAll()
        case "consoles":
            loadingConsoles = false
            let items = event["items"] as? [[String: Any]] ?? []
            consoles = items.map {
                Console(id: $0.str("serverId"),
                        name: $0["name"] as? String ?? "Xbox",
                        powerState: $0.str("powerState"),
                        consoleType: $0.str("consoleType"),
                        wirelessWarning: $0.bool("wirelessWarning"),
                        remoteManagement: $0.bool("remoteManagement"))
            }.filter { !$0.id.isEmpty }
            for c in consoles where c.isOn { waking.remove(c.id) }
        case "library":
            let items = (event["items"] as? [[String: Any]] ?? []).map(Game.init).filter { !$0.id.isEmpty }
            if event["available"] as? Bool == false { cloudAvailable = false }
            // Keep cached art until the catalog has filled it in again.
            let cached = Dictionary(games.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            games = items.map { item in
                if !item.resolved, var old = cached[item.id], old.resolved {
                    old.recent = item.recent
                    return old
                }
                return item
            }
            libraryComplete = event.bool("complete")
            if libraryComplete {
                // Titles the catalog couldn't describe in any market are left out.
                games.removeAll { !$0.resolved }
                libraryLoading = false
                saveLibraryCache()
            }
        case "gameLogo":
            logos[event.str("titleId")] = event.str("url")
            UserDefaults.standard.set(logos, forKey: "gameLogos")
        case "profile":
            profile = Profile(xuid: event.str("xuid"), gamertag: event.str("gamertag"),
                              displayName: event.str("displayName"), picture: event.str("gamerpicUrl"))
            engine?.send(["cmd": "titleHistory"])
        case "friends":
            friends = (event["items"] as? [[String: Any]] ?? []).map(Friend.init)
                .sorted { ($0.online ? 0 : 1, $0.favorite ? 0 : 1, $0.name.lowercased())
                    < ($1.online ? 0 : 1, $1.favorite ? 0 : 1, $1.name.lowercased()) }
        case "titleHistory":
            titleProgress = (event["items"] as? [[String: Any]] ?? []).map(TitleProgress.init)
        case "achievements":
            let items = (event["items"] as? [[String: Any]] ?? []).map(Achievement.init)
            achievements[event.str("titleId")] = items
            checkUnlocks(titleId: event.str("titleId"), items: items)
        case "power":
            let id = event.str("consoleId")
            if event.bool("ok") {
                // The console takes a few seconds to report On; poll a few times.
                Task {
                    for _ in 0..<6 {
                        try? await Task.sleep(for: .seconds(4))
                        refreshConsoles()
                        if consoles.first(where: { $0.id == id })?.isOn == true { break }
                    }
                    waking.remove(id)
                }
            } else {
                waking.remove(id)
            }
        case "stream":
            let previous = lifecycle
            lifecycle = event.str("lifecycle").isEmpty ? lifecycle : event.str("lifecycle")
            status = event.str("status")
            streamError = event.str("error")
            if lifecycle == "connected", previous != "connected" {
                if prefs.hapticFeedback { UINotificationFeedbackGenerator().notificationOccurred(.success) }
                queueSeconds = 0
                watchAchievements()
                checkBatteries()
            }
            // A drop the player didn't ask for: offer to reconnect.
            if ["failed", "disconnected"].contains(lifecycle), previous == "connected", !userStopped,
               let target = streaming {
                dropped = (target, Date())
            }
        case "streamEnded":
            renderer.reset()
            rumble.stopAll()
        case "rumble":
            rumble.play(event)
        case "queue":
            queueSeconds = event.int("seconds")
        case "network":
            network.rttMs = event["rttMs"] as? Double ?? 0
            network.jitterMs = event["jitterMs"] as? Double ?? 0
            if !event.bool("ok") { network.rttMs = 0 }
        case "stats":
            stats = StreamStats(
                bitrateKbps: event.int("bitrateKbps"),
                fps: event["fps"] as? Double ?? 0,
                rttMs: event["rttMs"] as? Double ?? 0,
                jitterMs: event["jitterMs"] as? Double ?? 0,
                packetsLost: event.int("packetsLost"))
        case "resolution":
            videoSize = CGSize(width: event.int("width"), height: event.int("height"))
        case "error":
            let context = event.str("context")
            let message = event["message"] as? String ?? "Something went wrong"
            switch context {
            case "consoles": loadingConsoles = false
            case "library": libraryLoading = false
            case "friends", "profile", "titleHistory", "achievements":
                return // social panels show their own empty states
            default: break
            }
            lastError = message
        default:
            break
        }
    }
}
