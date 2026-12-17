// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import AVFoundation
import Network
import GameController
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
    /// Remote Play; with a game when it was started on the console from NexusOS.
    case console(Console, Game?)
    case game(Game)

    var id: String {
        switch self {
        case .console(let c, _): "console-\(c.id)"
        case .game(let g): "game-\(g.id)"
        }
    }

    var title: String {
        switch self {
        case .console(let c, let g): g?.name ?? c.name
        case .game(let g): g.name
        }
    }

    /// The game being played, if known.
    var game: Game? {
        switch self {
        case .console(_, let g): g
        case .game(let g): g
        }
    }

    var backdrop: String { game?.backdropArt ?? "" }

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
    /// Identifies the network (interface and router) so what worked on it can be reused.
    var key = ""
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
    /// Frame pacing and loss recovery: "off" (lowest latency, as before 0.6.2),
    /// "balanced" (default) or "smooth".
    var smoothness = "balanced"
    /// Frames per second asked of the console when a stream starts: 60 or 30.
    var frameRate = 60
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
    /// Picture sharpening, 0 (off) … 1.
    var sharpness = 0.0
    /// Fill the screen (crop the edges) instead of fitting the picture.
    var fillScreen = false
    /// Physical controller stick and trigger dead zones (0 … 0.3).
    var stickDeadzone = 0.0
    var triggerDeadzone = 0.0
    /// Offer to lower the quality when the connection struggles mid-game.
    var connectionWarnings = true
    /// Wake consoles that are asleep when NexusOS opens, so they're ready by the time
    /// a game is picked.
    var wakeOnOpen = false
    /// Soft clicks as focus moves and on select/back in the menus.
    var interfaceSounds = true
    /// A short chime when NexusOS opens.
    var startupSound = true
    /// Keyboard and mouse play: Auto, always as a controller, or off.
    var mkbMode = KeyboardMouseMode.auto
    /// Mouse look speed (0.25 … 4) and direction, when the mouse acts as a stick.
    var mouseSensitivity = 1.0
    var mouseInvertY = false
    /// Changed keys (key name → action); empty means the default keys.
    var keyMap: [String: String] = [:]

    init() {}
    init(from decoder: Decoder) throws {
        // Tolerates older saved preferences that lack newer keys.
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let d = StreamPrefs()
        resolution = (try? c.decode(String.self, forKey: .resolution)) ?? d.resolution
        bitrateKbps = (try? c.decode(Int.self, forKey: .bitrateKbps)) ?? d.bitrateKbps
        highProfile = (try? c.decode(Bool.self, forKey: .highProfile)) ?? d.highProfile
        fastLocalRecovery = (try? c.decode(Bool.self, forKey: .fastLocalRecovery)) ?? d.fastLocalRecovery
        smoothness = (try? c.decode(String.self, forKey: .smoothness)) ?? d.smoothness
        frameRate = (try? c.decode(Int.self, forKey: .frameRate)) ?? d.frameRate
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
        sharpness = (try? c.decode(Double.self, forKey: .sharpness)) ?? d.sharpness
        fillScreen = (try? c.decode(Bool.self, forKey: .fillScreen)) ?? d.fillScreen
        stickDeadzone = (try? c.decode(Double.self, forKey: .stickDeadzone)) ?? d.stickDeadzone
        triggerDeadzone = (try? c.decode(Double.self, forKey: .triggerDeadzone)) ?? d.triggerDeadzone
        connectionWarnings = (try? c.decode(Bool.self, forKey: .connectionWarnings)) ?? d.connectionWarnings
        wakeOnOpen = (try? c.decode(Bool.self, forKey: .wakeOnOpen)) ?? d.wakeOnOpen
        interfaceSounds = (try? c.decode(Bool.self, forKey: .interfaceSounds)) ?? d.interfaceSounds
        startupSound = (try? c.decode(Bool.self, forKey: .startupSound)) ?? d.startupSound
        mkbMode = (try? c.decode(KeyboardMouseMode.self, forKey: .mkbMode)) ?? d.mkbMode
        mouseSensitivity = (try? c.decode(Double.self, forKey: .mouseSensitivity)) ?? d.mouseSensitivity
        mouseInvertY = (try? c.decode(Bool.self, forKey: .mouseInvertY)) ?? d.mouseInvertY
        keyMap = (try? c.decode([String: String].self, forKey: .keyMap)) ?? d.keyMap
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

    // Games installed on each console (by console id), for Remote Play launches.
    @Published var installed: [String: [Game]] = [:]
    /// A game to start on the console once its stream has connected (a sleeping
    /// console can't take the launch command until it's awake).
    private var pendingLaunch: (consoleId: String, productId: String)?
    /// Waking a console before Remote Play starts.
    private var wakeTask: Task<Void, Never>?
    /// "Never registered" has been retried (wake and connect again) for this stream.
    private var registerRetried = false
    /// The latest sanitised log copy, ready to share.
    @Published var exportedLog: URL?
    /// The stream in the system's floating Picture in Picture window.
    lazy var pip = StreamPiP(layer: renderer.layer)
    @Published private(set) var inPiP = false
    /// Per network: whether Remote Play connected using IPv4 and IPv6 from the start
    /// (true) or IPv4 first (false). Reused so later connections there are quick.
    private var iceStrategy: [String: Bool] =
        UserDefaults.standard.dictionary(forKey: "iceStrategy") as? [String: Bool] ?? [:]
    /// The network and strategy the current stream started with.
    private var streamNetwork = ""
    private var streamDualFirst = false
    private var streamAttempt = 1
    /// Whether the attempt in progress offers IPv6 as well (engine-reported).
    private var streamDualNow = false
    private var networkChangeTask: Task<Void, Never>?
    /// The console never reported On after a wake request for this stream.
    @Published var wakeFailed = false
    /// When the current stream was asked for (shown as elapsed time while connecting).
    private(set) var startedAt = Date()
    /// True while a console is being woken for Remote Play; the engine's idle
    /// stream state is ignored meanwhile so the waking message stays up.
    private var wakingForStream = false

    // Stream
    @Published var streaming: StreamTarget?
    @Published var lifecycle = "idle"
    @Published var status = ""
    @Published var streamError = ""
    @Published var stats = StreamStats()
    @Published var videoSize: CGSize = .zero
    /// Estimated wait in the cloud queue (seconds), while waiting.
    @Published var queueSeconds = 0
    /// The game's latest touch layout hint (only sent while touch input is reported on).
    @Published var touchHint: TouchHint?
    private var touchHintSeq = 0
    private var touchInputReported = false
    /// The player is shrunk to a corner while browsing.
    @Published var minimized = false
    /// An external display (or AirPlay) is showing the stream.
    @Published var externalDisplay = false
    @Published var toast: Toast?
    @Published var network = NetworkCheck()
    /// The connection has been poor for a while during play (offer a lower quality).
    @Published var struggling = false
    private var badSince: Date?
    private var goodSince: Date?
    private var strugglingDismissed = false
    /// A stream that dropped unexpectedly, offered for reconnecting.
    @Published var dropped: (target: StreamTarget, at: Date)?
    /// What you played last, for Home's Jump back in.
    @Published var lastPlayed: LastPlayed? {
        didSet {
            guard !Demo.on, lastPlayed != oldValue else { return }
            UserDefaults.standard.set(lastPlayed.flatMap { try? JSONEncoder().encode($0) }, forKey: "lastPlayed")
        }
    }
    /// How past sessions went, per network and console (or the cloud).
    var sessionHealth: [String: SessionHealth] =
        (UserDefaults.standard.data(forKey: "sessionHealth"))
            .flatMap { try? JSONDecoder().decode([String: SessionHealth].self, from: $0) } ?? [:]
    /// The session being measured: its key, when it started, and its time so far.
    var session: (key: String, started: Date, seconds: Double, rough: Double, lastStats: Date?)?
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
           var saved = try? JSONDecoder().decode(StreamPrefs.self, from: data) {
            // Before 0.6 "lower quality" during a struggling stream switched to 720p for
            // good. That switch now lasts one stream; move anyone left on it back once.
            if !UserDefaults.standard.bool(forKey: "migratedFrom720"), saved.resolution == "p720" {
                saved.apply(.balanced, wide: false)
            }
            UserDefaults.standard.set(true, forKey: "migratedFrom720")
            prefs = saved
        } else {
            UserDefaults.standard.set(true, forKey: "migratedFrom720")
            var defaults = StreamPrefs()
            if UIDevice.current.userInterfaceIdiom == .pad { defaults.bitrateKbps = 30_000 }
            prefs = defaults
        }
        favourites = Set(UserDefaults.standard.stringArray(forKey: "favourites") ?? [])
        lastPlayed = UserDefaults.standard.data(forKey: "lastPlayed")
            .flatMap { try? JSONDecoder().decode(LastPlayed.self, from: $0) }
        logos = UserDefaults.standard.dictionary(forKey: "gameLogos") as? [String: String] ?? [:]
        games = Self.loadLibraryCache()
        installed = Self.loadInstalledCache()
        let engine = NexusEngine(video: renderer) { [weak self] event in
            Task { @MainActor in self?.handle(event) }
        }
        // Demo mode (design work, CI screenshots) never talks to Xbox.
        self.engine = Demo.on ? nil : engine
        renderer.onNeedsKeyframe = { [weak engine] in engine?.send(["cmd": "videoRecovery"]) }
        pip.onRestore = { [weak self] in
            DispatchQueue.main.async { self?.minimized = false }
        }
        pip.onActiveChange = { [weak self] active in
            DispatchQueue.main.async { self?.pipChanged(active) }
        }
        // Controllers keep working while the game plays in Picture in Picture.
        GCController.shouldMonitorBackgroundEvents = true
        controllers.engine = self.engine
        controllers.mkb.onKeyMapChanged = { [weak self] map in self?.prefs.keyMap = map }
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
            let key = path.status != .satisfied ? ""
                : kind == "Cellular" ? "cellular"
                : kind + "|" + path.gateways.map { "\($0)" }.sorted().joined(separator: ",")
            Task { @MainActor in
                self?.network.interface = kind
                self?.network.constrained = constrained
                self?.networkChanged(to: key)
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
        installed = [:]
        try? FileManager.default.removeItem(at: Self.libraryCacheURL)
        try? FileManager.default.removeItem(at: Self.installedCacheURL)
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

    /// Just friends' presence (Home keeps it fresh while it's on screen).
    func refreshFriends() {
        guard auth == .signedIn, streaming == nil, UIApplication.shared.applicationState == .active else { return }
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
        begin(.console(console, nil))
        startHome(console, launching: nil)
    }

    /// Starts `game` on the console, then streams the console (Remote Play).
    func play(_ game: Game, on console: Console) {
        fetchLogo(game)
        touchLayouts.load(for: game)
        begin(.console(console, game))
        startHome(console, launching: game.productId)
    }

    /// Remote Play needs the console awake: Microsoft's service asks it to register a
    /// session, and a sleeping console reached only over the internet (mobile data,
    /// another Wi-Fi) may never answer ("server never registered"). So a console that
    /// isn't on is woken through Xbox Live first, and the stream starts once it
    /// reports On — the same order as the Linux dashboard.
    private func startHome(_ console: Console, launching productId: String?) {
        let current = consoles.first { $0.id == console.id } ?? console
        if current.isOn || !current.remoteManagement {
            // The game is started once the stream is up: a launch sent while Remote Play
            // is still setting up can be lost, leaving the console on its home screen.
            if let productId { pendingLaunch = (console.id, productId) }
            engine?.send(["cmd": "startHome", "serverId": console.id, "name": console.name])
            return
        }
        wakeThenStart(console, launching: productId, message: "Waking \(console.name)…")
    }

    private func wakeThenStart(_ console: Console, launching productId: String?, message: String) {
        wakeTask?.cancel()
        wakingForStream = true
        status = message
        waking.insert(console.id)
        engine?.send(["cmd": "power", "consoleId": console.id, "on": true])
        let targetId = streaming?.id
        wakeTask = Task { [weak self] in
            let deadline = Date().addingTimeInterval(60)
            var awake = false
            while Date() < deadline {
                try? await Task.sleep(for: .seconds(3))
                guard let self, !Task.isCancelled, self.streaming?.id == targetId else { return }
                self.refreshConsoles()
                if self.consoles.first(where: { $0.id == console.id })?.isOn == true {
                    awake = true
                    break
                }
            }
            guard let self, !Task.isCancelled, self.streaming?.id == targetId else { return }
            self.waking.remove(console.id)
            guard awake else {
                // Remote Play can't start on a console that never came online: the
                // service would wait minutes and then report "never registered".
                self.wakingForStream = false
                self.wakeFailed = true
                self.lifecycle = "failed"
                self.status = ""
                self.streamError = "\(console.name) didn't wake up. Check it's set to Sleep (Settings → General → Power options, not Energy saving) with Remote features on, and that it's connected to the internet."
                return
            }
            // Give the console a moment to register with the streaming service.
            self.status = "\(console.name) is awake. Starting Remote Play…"
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled, self.streaming?.id == targetId else { return }
            if let productId { self.pendingLaunch = (console.id, productId) }
            self.wakingForStream = false
            self.engine?.send(["cmd": "startHome", "serverId": console.id, "name": console.name])
        }
    }

    /// Starts Remote Play without waiting for the console to report On (when the
    /// power state is wrong or slow to update).
    func connectAnyway(_ target: StreamTarget) {
        guard case .console(let c, let g) = target else { return }
        if streaming != nil { stop() }
        Task {
            try? await Task.sleep(for: .milliseconds(600))
            begin(.console(c, g))
            if let g { pendingLaunch = (c.id, g.productId) }
            engine?.send(["cmd": "startHome", "serverId": c.id, "name": c.name])
        }
    }

    /// What to try first on `key`: what worked there before; otherwise IPv4 and IPv6 on
    /// mobile data, and on any Wi-Fi other than a known home network (one where IPv4
    /// first worked), since those can't reach the console over the home LAN.
    private func dualStackFirst(on key: String) -> Bool {
        if let known = iceStrategy[key] { return known }
        if key == "cellular" { return true }
        return iceStrategy.contains { $0.key != "cellular" && $0.value == false }
    }

    private func rememberStrategy() {
        guard !streamNetwork.isEmpty, case .console? = streaming else { return }
        // The strategy the connecting attempt used (a retry may have switched it).
        let winner = streamDualNow
        guard iceStrategy[streamNetwork] != winner else { return }
        iceStrategy[streamNetwork] = winner
        UserDefaults.standard.set(iceStrategy, forKey: "iceStrategy")
    }

    /// The phone moved networks (left Wi-Fi for mobile data, say). The stream's
    /// connection can't follow it, so reconnect straight away on the new network
    /// instead of waiting for the old path to time out.
    private func networkChanged(to key: String) {
        let previous = network.key
        network.key = key
        guard previous != key, !key.isEmpty, let target = streaming, !userStopped,
              !streamNetwork.isEmpty, key != streamNetwork,
              ["connected", "connectingWebRTC", "readyToConnect"].contains(lifecycle) || dropped != nil
        else { return }
        networkChangeTask?.cancel()
        networkChangeTask = Task { [weak self] in
            // Let the new network settle (a handover can report several paths quickly).
            try? await Task.sleep(for: .seconds(1.5))
            guard let self, !Task.isCancelled, self.network.key == key, self.streaming != nil,
                  !self.userStopped, self.streamNetwork != key else { return }
            self.show(Toast(icon: "antenna.radiowaves.left.and.right", title: "Network changed",
                            detail: "Reconnecting on \(self.network.interface)…"))
            self.reconnect(target)
        }
    }

    /// Picture in Picture shows the display layer, so sharpening (a separate Metal
    /// layer) is paused while it's up.
    private func pipChanged(_ active: Bool) {
        inPiP = active
        renderer.setPicture(sharpness: active ? 0 : Float(prefs.sharpness), fill: prefs.fillScreen)
    }

    /// Moves the stream into the floating window now.
    func startPiP() { pip.start() }

    /// Asks the engine for a copy of its log with private details removed; the copy
    /// arrives as `exportedLog`.
    func exportLog() {
        exportedLog = nil
        engine?.send(["cmd": "exportLog"])
    }

    /// The service's "never registered" failure, in words a person can act on.
    private static func friendlyStreamError(_ error: String) -> String {
        if error.contains("NeverRegistered") || error.contains("WaitingForServerToRegister") {
            return "Your Xbox didn't answer. Check it's set to Sleep power mode with Remote features on (Settings → Devices & connections → Remote features), or turn it on, then try again."
        }
        return error
    }

    /// Consoles this game is installed on.
    func consoles(with game: Game) -> [Console] {
        consoles.filter { console in
            (installed[console.id] ?? []).contains {
                (!game.productId.isEmpty && $0.productId == game.productId)
                    || (!game.xboxTitleId.isEmpty && $0.xboxTitleId == game.xboxTitleId)
            }
        }
    }

    /// The cloud version of a console game, if Game Pass streams it.
    func cloudVersion(of game: Game) -> Game? {
        if game.isCloud { return game }
        return games.first {
            (!game.productId.isEmpty && $0.productId == game.productId)
                || (!game.xboxTitleId.isEmpty && $0.xboxTitleId == game.xboxTitleId)
        }
    }

    /// Every console's games, most recently played first, without duplicates.
    var consoleGames: [Game] {
        var seen = Set<String>()
        return consoles.flatMap { installed[$0.id] ?? [] }.filter { seen.insert($0.productId).inserted }
    }

    func refreshInstalled() {
        for console in consoles where console.canPlay && console.remoteManagement {
            engine?.send(["cmd": "installedApps", "consoleId": console.id])
        }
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
        if streaming != nil { stop(keepingQuality: true) }
        Task {
            try? await Task.sleep(for: .milliseconds(600))
            switch target {
            case .console(let c, let g?):
                // Already running on the console: just stream it again.
                begin(.console(c, g))
                engine?.send(["cmd": "startHome", "serverId": c.id, "name": c.name])
            case .console(let c, nil): play(c)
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
        struggling = false
        strugglingDismissed = false
        startedAt = Date()
        // Mobile data has no path over the home network: Remote Play starts with IPv4
        // and IPv6 there (IPv6 is what reached the console in testing) instead of
        // spending its first attempt on IPv4 alone.
        streamNetwork = network.key
        streamDualFirst = dualStackFirst(on: network.key)
        streamAttempt = 1
        engine?.send(["cmd": "settings", "dualStackFirst": streamDualFirst])
        wakeFailed = false
        registerRetried = false
        wakeTask?.cancel()
        wakingForStream = false
        badSince = nil
        tap(.medium)
        Feel.shared.gameStarting()
        configureAudioSession()
        renderer.reset()
        stats = StreamStats()
        streamError = ""
        status = "Starting…"
        lifecycle = "startingSession"
        streaming = target
        UIApplication.shared.isIdleTimerDisabled = true
        controllers.mkb.begin(target)
        controllers.start()
        controllers.recenterGyro()
        applyPrefs()
        if let g = target.game, !g.xboxTitleId.isEmpty, prefs.achievementToasts {
            achievementWatch = (g.xboxTitleId, nil)
        }
    }

    /// Ends the stream. A reconnect keeps a quality lowered for this game.
    func stop(keepingQuality: Bool = false) {
        guard streaming != nil else { return }
        finishSession()
        userStopped = true
        engine?.send(["cmd": "stop"])
        controllers.stop()
        controllers.mkb.end()
        rumble.stopAll()
        achievementTask?.cancel()
        achievementWatch = nil
        pendingLaunch = nil
        pip.setAutomatic(false)
        pip.stop()
        wakeTask?.cancel()
        wakeTask = nil
        wakingForStream = false
        if case .console(let c, _) = streaming { waking.remove(c.id) }
        minimized = false
        renderer.reset()
        UIApplication.shared.isIdleTimerDisabled = false
        streaming = nil
        if !keepingQuality { restoreQuality() }
        // Progress may have changed while playing.
        if auth == .signedIn { engine?.send(["cmd": "titleHistory"]) }
    }

    func applyPrefs() {
        controllers.tuning = InputTuning(gyroMode: prefs.gyroMode, gyroSensitivity: Float(prefs.gyroSensitivity),
                                         invertGyroY: prefs.invertGyroY, invertGyroX: prefs.invertGyroX,
                                         lookSensitivity: Float(prefs.lookSensitivity),
                                         remap: prefs.remap,
                                         stickDeadzone: Float(prefs.stickDeadzone),
                                         triggerDeadzone: Float(prefs.triggerDeadzone))
        renderer.setPicture(sharpness: Float(prefs.sharpness), fill: prefs.fillScreen)
        controllers.mkb.configure(mode: prefs.mkbMode, sensitivity: prefs.mouseSensitivity,
                                  invertY: prefs.mouseInvertY, keyMap: prefs.keyMap)
        rumble.controllers = prefs.rumbleController
        rumble.phoneFallback = prefs.rumblePhone
        engine?.send([
            "cmd": "settings",
            "resolution": prefs.resolution,
            "bitrateKbps": prefs.bitrateKbps,
            "highProfile": prefs.highProfile,
            "fastLocalRecovery": prefs.fastLocalRecovery,
            "smoothness": prefs.smoothness,
            "frameRate": prefs.frameRate,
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

    /// Tells the game whether on-screen touch controls are in use. On only while the
    /// layout has modes a game can switch: some games built for touch change their own
    /// interface when told touch is on, which would be wrong for any other layout.
    func reportTouchInput(_ enabled: Bool) {
        guard enabled != touchInputReported else { return }
        touchInputReported = enabled
        engine?.send(["cmd": "touchInput", "enabled": enabled])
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

    /// Poor for 6 s in a row → offer a lower quality; fine for 10 s → hide the offer.
    private func watchConnection(lostDelta: Int) {
        guard connected, prefs.connectionWarnings else { return }
        let bad = isRough(lostDelta: lostDelta)
        let now = Date()
        if bad {
            goodSince = nil
            if badSince == nil { badSince = now }
            if let since = badSince, now.timeIntervalSince(since) > 6, !strugglingDismissed,
               prefs.quality != .saver, !struggling {
                struggling = true
                if prefs.hapticFeedback { UINotificationFeedbackGenerator().notificationOccurred(.warning) }
            }
        } else {
            badSince = nil
            if goodSince == nil { goodSince = now }
            if let since = goodSince, now.timeIntervalSince(since) > 10 { struggling = false }
        }
    }

    /// Switch to the battery-saver picture and restart the stream.
    func lowerQuality() {
        struggling = false
        // For this stream only: the usual picture comes back with the next one.
        if qualityBeforeLowering == nil { qualityBeforeLowering = prefs }
        prefs.apply(.saver, wide: false)
        if let target = streaming { reconnect(target) }
    }

    /// The picture settings to restore once the stream that lowered them ends.
    private var qualityBeforeLowering: StreamPrefs?

    private func restoreQuality() {
        guard let before = qualityBeforeLowering else { return }
        qualityBeforeLowering = nil
        prefs.resolution = before.resolution
        prefs.bitrateKbps = before.bitrateKbps
        prefs.highProfile = before.highProfile
    }

    /// Wakes consoles that are asleep when NexusOS opens (setting), once per opening.
    private var wokeOnOpen = false

    /// A line in the engine log (Share log), for events only the app sees.
    func note(_ text: String) {
        engine?.send(["cmd": "note", "text": text])
    }

    func appBecameActive() {
        // The Xbox logins last a few hours; renew them if they ran out while the app
        // was in the background (the engine logs each step).
        if auth == .signedIn { engine?.send(["cmd": "resume"]) }
        wokeOnOpen = false
        wakeOnOpenIfWanted()
        getReady()
    }

    func appWentToBackground() {
        wokeOnOpen = false
    }

    private func wakeOnOpenIfWanted() {
        guard prefs.wakeOnOpen, !wokeOnOpen, auth == .signedIn, streaming == nil, !consoles.isEmpty else { return }
        wokeOnOpen = true
        for console in consoles where console.canWake && !waking.contains(console.id) {
            waking.insert(console.id)
            engine?.send(["cmd": "power", "consoleId": console.id, "on": true])
        }
    }

    func dismissStruggling() {
        struggling = false
        strugglingDismissed = true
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

    nonisolated private static var installedCacheURL: URL {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("installed-v1.json")
    }

    nonisolated private static func loadInstalledCache() -> [String: [Game]] {
        guard let data = try? Data(contentsOf: installedCacheURL) else { return [:] }
        return (try? JSONDecoder().decode([String: [Game]].self, from: data)) ?? [:]
    }

    private func saveInstalledCache() {
        let installed = self.installed
        Task.detached(priority: .background) {
            if let data = try? JSONEncoder().encode(installed) {
                try? data.write(to: Self.installedCacheURL, options: .atomic)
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
        case "tokensRenewed":
            // Back from the background with a renewed login: reload what may have
            // failed or gone stale while it was expired.
            if event.bool("resume") {
                lastError = nil
                refreshAll()
            }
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
            wakeOnOpenIfWanted()
            refreshInstalled()
        case "installedApps":
            guard event.bool("ok") else { break }
            let list = (event["items"] as? [[String: Any]] ?? []).map { Game(installed: $0) }
                .filter { !$0.productId.isEmpty && !$0.name.isEmpty }
            installed[event.str("consoleId")] = list
            saveInstalledCache()
        case "launch":
            let id = event.str("consoleId")
            if !event.bool("ok"), case .console(let c, let g?) = streaming, c.id == id {
                let reason = event.str("message")
                show(Toast(icon: "exclamationmark.triangle", title: "Couldn't start \(g.name)",
                           detail: reason.isEmpty ? "Start it from the console's home screen."
                               : "Start it from the console's home screen. (\(reason))"))
            }
        case "library":
            let items = (event["items"] as? [[String: Any]] ?? []).map { Game($0) }.filter { !$0.id.isEmpty }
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
            fillLastPlayedGame()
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
            if wakingForStream { break }
            let previous = lifecycle
            lifecycle = event.str("lifecycle").isEmpty ? lifecycle : event.str("lifecycle")
            status = event.str("status")
            streamError = Self.friendlyStreamError(event.str("error"))
            // The console never answered the service: wake it and try once more.
            let raw = event.str("error")
            if lifecycle == "failed", previous != "connected", !registerRetried, !userStopped,
               raw.contains("NeverRegistered") || raw.contains("WaitingForServerToRegister"),
               case .console(let c, let g)? = streaming {
                registerRetried = true
                engine?.send(["cmd": "stop"])
                renderer.reset()
                lifecycle = "startingSession"
                streamError = ""
                let console = consoles.first { $0.id == c.id } ?? c
                wakeThenStart(console, launching: g?.productId,
                              message: "\(c.name) didn't answer. Waking it and trying again…")
                return
            }
            streamAttempt = max(1, event.int("attempt"))
            streamDualNow = event.bool("dualStack")
            if event.bool("highProfileRefused"), prefs.highProfile {
                // The console couldn't use it; don't lose a first attempt to it every time.
                prefs.highProfile = false
                show(Toast(icon: "film", title: "High-quality profile turned off",
                           detail: "Your Xbox couldn't use it. Standard quality connects first time."), seconds: 5)
            }
            if lifecycle == "connected", previous != "connected" {
                rememberStrategy()
                pip.setAutomatic(true)
                if let launch = pendingLaunch {
                    pendingLaunch = nil
                    engine?.send(["cmd": "launch", "consoleId": launch.consoleId, "productId": launch.productId])
                }
                if prefs.hapticFeedback { UINotificationFeedbackGenerator().notificationOccurred(.success) }
                queueSeconds = 0
                if let target = streaming { startSession(target) }
                watchAchievements()
                checkBatteries()
            }
            // A drop the player didn't ask for: offer to reconnect.
            if ["failed", "disconnected"].contains(lifecycle), previous == "connected", !userStopped,
               let target = streaming {
                finishSession()
                dropped = (target, Date())
            }
        case "log":
            if event.bool("ok"), !event.str("path").isEmpty {
                exportedLog = URL(fileURLWithPath: event.str("path"))
            } else {
                exportedLog = nil
            }
        case "touchBundle":
            if let target = streaming {
                touchLayouts.setOfficial(event, for: TouchLayoutStore.key(for: target))
            }
        case "touchHint":
            if let target = streaming {
                touchLayouts.applyOfficialHint(action: event.str("action"), layoutId: event.str("layoutId"),
                                               for: TouchLayoutStore.key(for: target))
            }
            touchHintSeq += 1
            touchHint = TouchHint(seq: touchHintSeq,
                                  action: TouchHint.Action(rawValue: event.str("action")) ?? .default,
                                  layoutId: event.str("layoutId"))
        case "streamEnded":
            touchHint = nil
            if let target = streaming { touchLayouts.clearOfficial(for: TouchLayoutStore.key(for: target)) }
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
            let lostBefore = stats.packetsLost
            stats = StreamStats(
                bitrateKbps: event.int("bitrateKbps"),
                fps: event["fps"] as? Double ?? 0,
                rttMs: event["rttMs"] as? Double ?? 0,
                jitterMs: event["jitterMs"] as? Double ?? 0,
                packetsLost: event.int("packetsLost"))
            watchConnection(lostDelta: stats.packetsLost - lostBefore)
            measureSession(rough: isRough(lostDelta: stats.packetsLost - lostBefore))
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
