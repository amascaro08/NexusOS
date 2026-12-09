// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import AVFoundation
import SwiftUI
import UIKit

struct Console: Identifiable, Equatable, Hashable {
    let id: String
    let name: String
    let powerState: String
    let consoleType: String
    let wirelessWarning: Bool

    var isOn: Bool { powerState == "On" }
    var canPlay: Bool { powerState == "On" || powerState == "ConnectedStandby" }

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
        case "ConnectedStandby": "Sleep"
        case "Off": "Off"
        default: powerState.isEmpty ? "Unknown" : powerState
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

/// Stream preferences, kept in UserDefaults.
struct StreamPrefs: Codable, Equatable {
    var resolution = "p1080"
    var bitrateKbps = 0
    var highProfile = false
    var fastLocalRecovery = false
    var showStats = false
    var getReady = true
    var hapticFeedback = true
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
    @Published var consoles: [Console] = []
    @Published var loadingConsoles = false
    @Published var lastError: String?

    /// The console being streamed (presents the stream screen).
    @Published var playing: Console?
    @Published var lifecycle = "idle"
    @Published var status = ""
    @Published var streamError = ""
    @Published var stats = StreamStats()
    @Published var videoSize: CGSize = .zero
    @Published var prefs: StreamPrefs {
        didSet { savePrefs() }
    }

    let renderer = H264Renderer()
    let controllers = ControllerInput()
    private var engine: NexusEngine?

    var connected: Bool { lifecycle == "connected" }
    var engineVersion: String { NexusEngine.version }

    init() {
        if let data = UserDefaults.standard.data(forKey: "streamPrefs"),
           let saved = try? JSONDecoder().decode(StreamPrefs.self, from: data) {
            prefs = saved
        } else {
            var defaults = StreamPrefs()
            // Larger screens default to a sharper request.
            if UIDevice.current.userInterfaceIdiom == .pad { defaults.bitrateKbps = 30_000 }
            prefs = defaults
        }
        let engine = NexusEngine(video: renderer) { [weak self] event in
            Task { @MainActor in self?.handle(event) }
        }
        self.engine = engine
        renderer.onNeedsKeyframe = { [weak engine] in engine?.send(["cmd": "videoRecovery"]) }
        controllers.engine = engine
        applyPrefs()
        engine.send(["cmd": "restore"])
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
    }

    func refreshConsoles() {
        guard auth == .signedIn else { return }
        loadingConsoles = true
        engine?.send(["cmd": "consoles"])
    }

    /// When the console list is on screen: connect early so Play starts sooner.
    func getReady() {
        guard prefs.getReady, playing == nil, consoles.contains(where: \.canPlay) else { return }
        engine?.send(["cmd": "prewarm"])
    }

    func play(_ console: Console) {
        guard playing == nil else { return }
        if prefs.hapticFeedback { UIImpactFeedbackGenerator(style: .medium).impactOccurred() }
        configureAudioSession()
        renderer.reset()
        stats = StreamStats()
        streamError = ""
        status = "Starting…"
        lifecycle = "startingSession"
        playing = console
        UIApplication.shared.isIdleTimerDisabled = true
        controllers.start()
        applyPrefs()
        engine?.send(["cmd": "startHome", "serverId": console.id, "name": console.name])
    }

    func stop() {
        guard playing != nil else { return }
        engine?.send(["cmd": "stop"])
        controllers.stop()
        renderer.reset()
        UIApplication.shared.isIdleTimerDisabled = false
        playing = nil
    }

    func applyPrefs() {
        engine?.send([
            "cmd": "settings",
            "resolution": prefs.resolution,
            "bitrateKbps": prefs.bitrateKbps,
            "highProfile": prefs.highProfile,
            "fastLocalRecovery": prefs.fastLocalRecovery,
        ])
    }

    private func savePrefs() {
        if let data = try? JSONEncoder().encode(prefs) {
            UserDefaults.standard.set(data, forKey: "streamPrefs")
        }
        applyPrefs()
    }

    private func configureAudioSession() {
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, mode: .moviePlayback, options: [.mixWithOthers])
        try? session.setPreferredIOBufferDuration(0.005)
        try? session.setActive(true)
    }

    // MARK: - Engine events

    private func handle(_ event: [String: Any]) {
        let type = event["type"] as? String ?? ""
        switch type {
        case "signedOut":
            auth = .signedOut
            consoles = []
        case "restoring":
            auth = .working
        case "deviceCode":
            let code = event["userCode"] as? String ?? ""
            let link = (event["verificationUriComplete"] as? String).flatMap { $0.isEmpty ? nil : $0 }
                ?? (event["verificationUri"] as? String) ?? "https://microsoft.com/link"
            auth = .code(code, URL(string: link))
        case "signedIn":
            auth = .signedIn
            remotePlayAvailable = event["remotePlay"] as? Bool ?? true
            lastError = nil
            refreshConsoles()
        case "consoles":
            loadingConsoles = false
            let items = event["items"] as? [[String: Any]] ?? []
            consoles = items.map {
                Console(id: $0["serverId"] as? String ?? "",
                        name: $0["name"] as? String ?? "Xbox",
                        powerState: $0["powerState"] as? String ?? "",
                        consoleType: $0["consoleType"] as? String ?? "",
                        wirelessWarning: $0["wirelessWarning"] as? Bool ?? false)
            }.filter { !$0.id.isEmpty }
        case "stream":
            let previous = lifecycle
            lifecycle = event["lifecycle"] as? String ?? lifecycle
            status = event["status"] as? String ?? ""
            streamError = event["error"] as? String ?? ""
            if lifecycle == "connected", previous != "connected", prefs.hapticFeedback {
                UINotificationFeedbackGenerator().notificationOccurred(.success)
            }
        case "streamEnded":
            renderer.reset()
        case "stats":
            stats = StreamStats(
                bitrateKbps: event["bitrateKbps"] as? Int ?? 0,
                fps: event["fps"] as? Double ?? 0,
                rttMs: event["rttMs"] as? Double ?? 0,
                jitterMs: event["jitterMs"] as? Double ?? 0,
                packetsLost: event["packetsLost"] as? Int ?? 0)
        case "resolution":
            videoSize = CGSize(width: event["width"] as? Int ?? 0, height: event["height"] as? Int ?? 0)
        case "error":
            let context = event["context"] as? String ?? ""
            let message = event["message"] as? String ?? "Something went wrong"
            if context == "consoles" { loadingConsoles = false }
            lastError = message
        default:
            break
        }
    }
}
