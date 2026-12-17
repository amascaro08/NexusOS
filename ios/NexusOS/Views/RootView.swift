// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

struct RootView: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject private var pad = PadNavigator.shared.mode
    @State private var splash = Splash.showing
    @State private var opened = Date()
    @State private var slowRestore = false

    /// The animated logo stays up while a saved sign-in is restored (at least long
    /// enough for one lap of the light), then opens into the app. It never comes back.
    private enum Splash { case showing, leaving, gone }

    var body: some View {
        content
            .overlay {
                if splash != .gone {
                    SplashView(leaving: splash == .leaving, detail: slowRestore ? "Signing in…" : nil)
                        .allowsHitTesting(splash == .showing)
                        .transition(.opacity)
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if pad.active && splash == .gone && model.streaming == nil {
                    PadHintBar(signedIn: model.auth == .signedIn)
                        .transition(.opacity.combined(with: .move(edge: .bottom)))
                }
            }
            .animation(.smooth(duration: 0.25), value: pad.active)
            .task { await runSplash() }
    }

    private func runSplash() async {
        if Demo.on && Demo.screen == "splash" { return }
        let minimum: TimeInterval = UIAccessibility.isReduceMotionEnabled ? 0.4 : 1.25
        while true {
            let waited = Date().timeIntervalSince(opened)
            let ready = model.auth != .unknown && model.auth != .working
            if ready && waited >= minimum { break }
            if waited > 3 && !slowRestore { slowRestore = true }
            try? await Task.sleep(for: .milliseconds(80))
            if Task.isCancelled { splash = .gone; return }
        }
        splash = .leaving
        try? await Task.sleep(for: .milliseconds(420))
        withAnimation(.easeOut(duration: 0.2)) { splash = .gone }
    }

    private var content: some View {
        Group {
            switch model.auth {
            case .unknown:
                Color.clear
            case .signedOut, .code, .working:
                SignInView()
            case .signedIn:
                if Demo.on && Demo.screen == "detail", let game = model.games.first {
                    NavigationStack { GameDetailView(game: game) }
                } else if Demo.on && Demo.screen == "consolegame", let game = model.consoleGames.first {
                    NavigationStack { GameDetailView(game: game) }
                } else {
                    MainTabs()
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ExternalDisplayAccessory(place: "app").frame(width: 0, height: 0))
        .background(Theme.background.ignoresSafeArea())
        .animation(.smooth, value: model.auth)
        .overlay(alignment: .bottomTrailing) {
            if model.minimized, let target = model.streaming {
                MiniPlayer(target: target)
            }
        }
        .overlay { if model.streaming == nil || model.minimized { ToastView() } }
        .fullScreenCover(isPresented: Binding(
            get: { model.streaming != nil && !model.minimized },
            set: { shown in if !shown, !model.minimized { model.stop() } })) {
            if let target = model.streaming {
                StreamScreen(target: target)
                    .environmentObject(model)
                    .environmentObject(model.controllers)
                    .environmentObject(model.touchLayouts)
            }
        }
    }
}

/// The stream shrunk to a corner while you browse (the queue, your library, friends).
/// Tap to go back to the game; drag it to any corner.
struct MiniPlayer: View {
    @EnvironmentObject private var model: AppModel
    let target: StreamTarget
    @State private var corner = Alignment.bottomTrailing
    @State private var drag = CGSize.zero

    var body: some View {
        GeometryReader { geo in
            let width = min(260, geo.size.width * 0.42)
            card(width: width)
                .offset(drag)
                .gesture(DragGesture()
                    .onChanged { drag = $0.translation }
                    .onEnded { value in
                        let end = CGPoint(x: value.predictedEndLocation.x, y: value.predictedEndLocation.y)
                        let right = end.x > geo.size.width / 2
                        let bottom = end.y > geo.size.height / 2
                        withAnimation(.spring(duration: 0.35)) {
                            corner = bottom ? (right ? .bottomTrailing : .bottomLeading)
                                : (right ? .topTrailing : .topLeading)
                            drag = .zero
                        }
                    })
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: corner)
                .padding(.horizontal, 14)
                .padding(.vertical, 70)
        }
        .transition(.scale(scale: 0.6).combined(with: .opacity))
    }

    private func card(width: CGFloat) -> some View {
        VStack(spacing: 0) {
            ZStack {
                if model.connected && !model.externalDisplay {
                    VideoView(renderer: model.renderer)
                } else {
                    Color.black.overlay {
                        VStack(spacing: 4) {
                            ProgressView().tint(.white)
                            Text(model.queueSeconds > 0 ? "In the queue · \(max(1, (model.queueSeconds + 30) / 60)) min"
                                 : model.status.isEmpty ? "Connecting…" : model.status)
                                .font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                }
            }
            .frame(width: width, height: width * 9 / 16)
            .onTapGesture { withAnimation(.smooth) { model.minimized = false } }
            HStack(spacing: 0) {
                Text(target.title).font(.caption.weight(.semibold)).lineLimit(1)
                    .padding(.leading, 12)
                Spacer(minLength: 4)
                Button { withAnimation(.smooth) { model.minimized = false } } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                        .frame(width: Metrics.tapTarget, height: Metrics.tapTarget)
                        .contentShape(.rect)
                }
                .accessibilityLabel("Back to the game")
                Button { model.stop() } label: {
                    Image(systemName: "xmark")
                        .frame(width: Metrics.tapTarget, height: Metrics.tapTarget)
                        .contentShape(.rect)
                }
                .accessibilityLabel("End stream")
            }
            .font(.subheadline.weight(.semibold))
            .buttonStyle(PressableStyle())
            .frame(width: width)
            .background(.ultraThinMaterial)
        }
        .clipShape(.rect(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(Theme.cardBorder))
        .shadow(color: .black.opacity(0.5), radius: 16, y: 6)
    }
}

/// The same sections as the Linux dashboard. Phones get a tab bar; iPad, wide windows
/// and an unfolded iPhone Duo get a sidebar (the system adapts the same tabs).
struct MainTabs: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var updater: AppUpdater
    @Environment(\.horizontalSizeClass) private var sizeClass
    @SceneStorage("tab") private var tab = "home"
    @State private var showSettings = false
    /// Each tab's pushed pages (so a controller can open them, and the Xbox button can
    /// go back to the top).
    @State private var paths: [String: NavigationPath] = [:]

    var body: some View {
        TabView(selection: $tab) {
            Tab("Home", systemImage: "house.fill", value: "home") {
                section("home") { HomeView(showSettings: $showSettings) }
            }
            Tab("Cloud Gaming", systemImage: "cloud.fill", value: "cloud") {
                section("cloud") { CloudView(showSettings: $showSettings) }
            }
            Tab("My Xbox", systemImage: "xbox.logo", value: "xbox") {
                section("xbox") { MyXboxView(showSettings: $showSettings) }
            }
            Tab("Social", systemImage: "person.2.fill", value: "social") {
                section("social") { SocialView(showSettings: $showSettings) }
            }
            // iPad's sidebar has room for Settings; on iPhone it opens from your avatar
            // (a sixth tab would push Social into "More").
            if sizeClass == .regular {
                Tab("Settings", systemImage: "gearshape.fill", value: "settings") {
                    NavigationStack { SettingsView() }
                }
                .defaultVisibility(.hidden, for: .tabBar)
            }
            // On iPhone a plain tab, not the system search tab: opening a game from the
            // system search tab could switch to another tab (0.6.9 landed on Social).
            // iPad keeps the system search tab, which opens games fine there (the plain
            // tab didn't show the genres on iPad). -legacySearchTab YES brings the old
            // tab back on iPhone too, for the UI tests.
            Tab("Search", systemImage: "magnifyingglass", value: "search",
                role: SearchView.systemTab(sizeClass) ? .search : nil) {
                section("search") { SearchView() }
            }
        }
        .tabViewStyle(.sidebarAdaptable)
        .toggleStyle(PadToggleStyle())
        .onAppear {
            if Demo.on {
                if let t = Demo.tab { tab = t }
                if Demo.screen == "settings" { showSettings = true }
            }
            registerPad()
        }
        .onChange(of: sizeClass) { registerPad() }
        .onChange(of: tab) { Feel.shared.tab() }
        .sheet(isPresented: $showSettings) {
            NavigationStack {
                SettingsView()
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { showSettings = false }
                        }
                    }
            }
            .toggleStyle(PadToggleStyle())
            .padDismissable()
            .environmentObject(model)
            .environmentObject(model.controllers)
            .environmentObject(model.touchLayouts)
            .environmentObject(updater)
            .presentationDragIndicator(.visible)
        }
    }

    private func section<Content: View>(_ key: String, @ViewBuilder _ content: () -> Content) -> some View {
        let path = Binding(get: { paths[key] ?? NavigationPath() }, set: { paths[key] = $0 })
        return NavigationStack(path: path) {
            content()
                .navigationDestination(for: Game.self) { GameDetailView(game: $0).padDismissable() }
                .navigationDestination(for: TitleProgress.self) { AchievementsView(title: $0).padDismissable() }
                .navigationDestination(for: Friend.self) { FriendView(friend: $0).padDismissable() }
        }
        .environment(\.padPush) { value in
            switch value.base {
            case let game as Game: path.wrappedValue.append(game)
            case let title as TitleProgress: path.wrappedValue.append(title)
            case let friend as Friend: path.wrappedValue.append(friend)
            default: break
            }
        }
    }

    /// Tells the controller navigation about the tabs, Settings and the way home.
    private func registerPad() {
        let tab = $tab
        let showSettings = $showSettings
        let paths = $paths
        let regular = sizeClass == .regular
        PadNavigator.shared.shell = PadShell(
            tabs: ["home", "cloud", "xbox", "social"] + (regular ? ["settings"] : []) + ["search"],
            tab: tab,
            openSettings: {
                if regular { tab.wrappedValue = "settings" } else { showSettings.wrappedValue = true }
            },
            closeSheets: { showSettings.wrappedValue = false },
            popToRoot: { paths.wrappedValue[tab.wrappedValue] = NavigationPath() })
    }
}
