// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

@main
struct NexusOSApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var model = AppModel()
    @StateObject private var updater = AppUpdater()
    @Environment(\.scenePhase) private var phase

    init() {
        // Game art is large and reused across screens; keep plenty of it around.
        URLCache.shared = URLCache(memoryCapacity: 96 << 20, diskCapacity: 768 << 20)
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .environmentObject(model.controllers)
                .environmentObject(model.touchLayouts)
                .environmentObject(updater)
                .onChange(of: phase, initial: true) { _, now in
                    if now == .active {
                        updater.checkIfDue()
                        model.appBecameActive()
                        Task { @MainActor in
                            try? await Task.sleep(for: .milliseconds(700))
                            Feel.shared.startup()
                        }
                    } else if now == .background {
                        model.appWentToBackground()
                    }
                }
                .tint(Theme.accentBright)
                // System buttons get square-cornered console buttons, not capsules.
                .buttonBorderShape(.roundedRectangle(radius: Metrics.buttonRadius))
                .preferredColorScheme(.dark)
        }
    }
}

/// The NexusOS palette (shared with the Linux shell's style). `accent` is the console
/// green that primary buttons are filled with; `accentBright` is for glows, the logo and
/// small marks on the dark background.
enum Theme {
    static let accent = Color(red: 0x10 / 255, green: 0x7c / 255, blue: 0x10 / 255)
    static let accentBright = Color(red: 0x2e / 255, green: 0xcc / 255, blue: 0x40 / 255)
    static let background = Color(red: 0x0a / 255, green: 0x0c / 255, blue: 0x0b / 255)
    static let tile = Color(red: 0x1e / 255, green: 0x22 / 255, blue: 0x21 / 255)
    static let tileHigh = Color(red: 0x2a / 255, green: 0x2f / 255, blue: 0x2d / 255)
    static let card = Color.white.opacity(0.06)
    static let cardBorder = Color.white.opacity(0.10)
    static let warn = Color(red: 0xf2 / 255, green: 0xc0 / 255, blue: 0x6b / 255)
}

/// Sends an external display (USB-C, AirPlay) its own scene, so the game fills the TV
/// while the phone becomes the controller.
final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        if session.role == .windowExternalDisplayNonInteractive {
            // Declared in Info.plist (UISceneConfigurations) too: without that, iOS
            // only mirrors the phone's screen to an AirPlay TV.
            let config = UISceneConfiguration(name: "External Display", sessionRole: session.role)
            config.delegateClass = ExternalDisplayDelegate.self
            return config
        }
        return UISceneConfiguration(name: nil, sessionRole: session.role)
    }
}

final class ExternalDisplayDelegate: NSObject, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        MainActor.assumeIsolated { attach(scene, attempt: 0) }
    }

    /// The display can connect while the app is still starting (mirroring already on
    /// at launch), before the model exists: wait for it.
    @MainActor private func attach(_ scene: UIWindowScene, attempt: Int) {
        guard let model = AppModel.shared else {
            if attempt < 50 {
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(100))
                    self.attach(scene, attempt: attempt + 1)
                }
            }
            return
        }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(rootView: ExternalScreen().environmentObject(model))
        window.isHidden = false
        self.window = window
        model.externalDisplay = true
        let size = scene.screen.bounds.size
        let scale = scene.screen.nativeScale
        model.note("External display connected: \(Int(size.width * scale))x\(Int(size.height * scale)), "
                   + "\(model.streaming == nil ? "no game running" : "game moves to the display")")
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        MainActor.assumeIsolated {
            AppModel.shared?.externalDisplay = false
            AppModel.shared?.note("External display disconnected")
            window = nil
        }
    }
}

/// What the TV shows: the game while streaming, otherwise a calm NexusOS screen.
struct ExternalScreen: View {
    @EnvironmentObject private var model: AppModel

    var body: some View {
        ZStack {
            Color.black
            if model.streaming != nil {
                VideoView(renderer: model.renderer)
                if !model.connected {
                    VStack(spacing: 12) {
                        ProgressView().controlSize(.large).tint(.white)
                        Text(model.streaming?.title ?? "").font(.title.bold())
                        Text(model.status).foregroundStyle(.secondary)
                    }
                }
            } else {
                VStack(spacing: 14) {
                    NexusLogo(size: 130)
                    Text("NexusOS").font(.largeTitle.bold())
                    Text("Pick a game on your phone").foregroundStyle(.secondary)
                }
            }
            ToastView()
        }
        .ignoresSafeArea()
        .preferredColorScheme(.dark)
    }
}
