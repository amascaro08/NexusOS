// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

struct HomeView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    @EnvironmentObject private var layouts: TouchLayoutStore
    @EnvironmentObject private var updater: AppUpdater
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.scenePhase) private var phase
    @ObservedObject private var palette = PaletteStore.shared
    @Binding var showSettings: Bool
    @State private var visible = false

    private var compact: Bool { sizeClass != .regular }

    private func reconnectCard(_ target: StreamTarget) -> some View {
        HStack(spacing: 14) {
            Image(systemName: "wifi.exclamationmark")
                .font(.title2)
                .foregroundStyle(Theme.warn)
            VStack(alignment: .leading, spacing: 2) {
                Text("Connection lost").font(.headline)
                Text(target.title).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            Button { model.reconnect(target) } label: {
                Label("Reconnect", systemImage: "arrow.clockwise")
            }
            .buttonStyle(.nexus(.primary, compact: true))
            IconButton(systemImage: "xmark", label: "Dismiss", glass: false) { model.dropped = nil }
        }
        .padding(.leading, 16).padding(.trailing, 10).padding(.vertical, 12)
        .card()
        .padding(.horizontal)
    }

    var body: some View {
        GeometryReader { geo in
            ScrollView {
                VStack(alignment: .leading, spacing: 28) {
                    hero(width: geo.size.width)
                    if let dropped = model.dropped, model.streaming == nil,
                       Date().timeIntervalSince(dropped.at) < 15 * 60 {
                        reconnectCard(dropped.target)
                    }
                    if let release = updater.banner {
                        UpdateCard(release: release).padding(.horizontal)
                    }
                    consoleStrip
                    if !model.consoleGames.isEmpty {
                        GameShelf(title: "On your Xbox", subtitle: "Starts on your console, played here with Remote Play.",
                                  games: Array(model.consoleGames.prefix(24)),
                                  width: posterWidth(for: geo.size.width, compact: compact))
                    }
                    FriendsStrip()
                    if !model.recentGames.isEmpty {
                        GameShelf(title: "Recent cloud games", games: Array(model.recentGames.prefix(20)),
                                  width: posterWidth(for: geo.size.width, compact: compact))
                    }
                    if !model.favouriteGames.isEmpty {
                        GameShelf(title: "Favourites", games: model.favouriteGames,
                                  width: posterWidth(for: geo.size.width, compact: compact))
                    }
                    if !controllers.hasController {
                        let touch = model.games.filter { layouts.hasCommunityLayout($0) }
                        if !touch.isEmpty {
                            GameShelf(title: "Play with touch",
                                      subtitle: "Touch layouts made for these games.",
                                      games: Array(touch.prefix(24)),
                                      width: posterWidth(for: geo.size.width, compact: compact))
                        }
                    }
                    ForEach(model.categories.prefix(3), id: \.self) { category in
                        GameShelf(title: category,
                                  games: Array(model.games.filter { $0.categories.contains(category) }.prefix(20)),
                                  width: posterWidth(for: geo.size.width, compact: compact))
                    }
                    if model.games.isEmpty && !model.libraryLoading && !model.cloudAvailable {
                        NoticeCard(systemImage: "cloud",
                                   title: "Cloud gaming needs Game Pass Ultimate",
                                   message: "Remote Play on your own Xbox still works from My Xbox.")
                            .padding(.horizontal)
                    }
                }
                .padding(.bottom, 32)
            }
            .ignoresSafeArea(edges: .top)
        }
        .background {
            LivingBackground(palette: palette.current, animate: alive)
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) { AccountButton(showSettings: $showSettings) }
        }
        .toolbarBackground(.hidden, for: .navigationBar)
        .refreshable { model.refreshAll() }
        .onAppear {
            visible = true
            model.checkNetwork()
        }
        .onDisappear { visible = false }
        .onChange(of: backgroundArt, initial: true) { _, art in palette.show(art: art) }
        // Friends' presence stays fresh while Home is on screen.
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(60))
                guard !Task.isCancelled else { return }
                model.refreshFriends()
                model.checkNetwork()
            }
        }
    }

    /// The background only moves while you can see it.
    private var alive: Bool {
        visible && phase == .active && model.streaming == nil && !ProcessInfo.processInfo.isLowPowerModeEnabled
    }

    /// The art the background takes its colours from: what you played last.
    private var backgroundArt: String {
        if let art = model.jumpBackIn?.art, !art.isEmpty { return art }
        return model.recentGames.first?.backdropArt ?? ""
    }

    // MARK: Hero

    @ViewBuilder
    private func hero(width: CGFloat) -> some View {
        let resume = model.jumpBackIn
        let featured = Array((model.recentGames.isEmpty ? model.games : model.recentGames)
            .filter { $0.id != resume?.game?.id }.prefix(resume == nil ? 6 : 5))
        let height = compact ? min(520, max(380, width * 1.15)) : min(560, max(400, width * 0.5))
        if featured.isEmpty && resume == nil {
            ZStack(alignment: .bottomLeading) {
                LinearGradient(colors: [Theme.accent.opacity(0.6), Theme.background],
                               startPoint: .top, endPoint: .bottom)
                VStack(alignment: .leading, spacing: 8) {
                    Text(greeting).font(.largeTitle.bold())
                    Text(model.libraryLoading ? "Loading your games…" : "Pick a console or a cloud game to start playing.")
                        .foregroundStyle(.secondary)
                }
                .padding()
            }
            .frame(height: 280)
        } else {
            TabView {
                if let resume {
                    ResumeHeroCard(last: resume, compact: compact, greeting: greeting)
                }
                ForEach(featured) { game in
                    HeroCard(game: game, compact: compact,
                             greeting: resume == nil && game == featured.first ? greeting : nil)
                }
            }
            .tabViewStyle(.page(indexDisplayMode: featured.count + (resume == nil ? 0 : 1) > 1 ? .always : .never))
            .frame(height: height)
        }
    }

    private var greeting: String {
        let name = model.profile.gamertag
        let hour = Calendar.current.component(.hour, from: .now)
        let part = hour < 12 ? "Good morning" : hour < 18 ? "Good afternoon" : "Good evening"
        return name.isEmpty ? part : "\(part), \(name)"
    }

    // MARK: Consoles

    @ViewBuilder
    private var consoleStrip: some View {
        if !model.consoles.isEmpty {
            Shelf(title: "Your consoles") {
                ForEach(model.consoles) { console in
                    MiniConsoleCard(console: console)
                }
            }
        }
    }
}

/// One featured game: full-bleed art, title, Play and Details.
struct HeroCard: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.padPush) private var push
    @EnvironmentObject private var layouts: TouchLayoutStore
    let game: Game
    let compact: Bool
    var greeting: String?

    var body: some View {
        ZStack(alignment: .bottomLeading) {
            // The art fills the card exactly; it never sizes the card (that pushed the
            // buttons out of view under the next shelf).
            Color.clear
                .overlay { Art(url: compact ? game.posterArt : game.backdropArt, width: compact ? 600 : 1400) }
                .clipped()
                .heroFade()
            VStack(alignment: .leading, spacing: 12) {
                if let greeting {
                    Text(greeting).font(.subheadline.weight(.semibold)).foregroundStyle(Theme.accentBright)
                }
                Text(game.name).font(compact ? .title.bold() : .largeTitle.bold()).lineLimit(2)
                if !game.summary.isEmpty && !compact {
                    Text(game.summary).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                        .frame(maxWidth: 560, alignment: .leading)
                }
                HStack(spacing: 10) {
                    Button { model.play(game) } label: {
                        Label("Play", systemImage: "play.fill").frame(minWidth: 96)
                    }
                    .buttonStyle(.nexus(.primary))
                    Button { push(game) } label: {
                        Label("Details", systemImage: "info.circle")
                    }
                    .buttonStyle(.nexus(.glass))
                    if layouts.hasCommunityLayout(game) {
                        Image(systemName: "hand.tap.fill")
                            .foregroundStyle(.secondary)
                            .accessibilityLabel("Touch controls")
                    }
                }
            }
            .padding(.horizontal, 20)
            .padding(.bottom, 44)
        }
    }
}

/// Compact console card for Home.
struct MiniConsoleCard: View {
    @EnvironmentObject private var model: AppModel
    let console: Console

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: console.symbol)
                .font(.title2)
                .foregroundStyle(console.isOn ? Theme.accentBright : .secondary)
                .frame(width: 48, height: 48)
                .background(Theme.tile, in: .rect(cornerRadius: 12))
            VStack(alignment: .leading, spacing: 2) {
                Text(console.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                HStack(spacing: 5) {
                    Text(model.waking.contains(console.id) ? "Waking…" : console.powerLabel)
                    if console.canPlay || console.canWake {
                        let health = model.connectionHealth(console: console)
                        if let word = health.level.word {
                            Text("·")
                            ConnectionDot(health: health, size: 6)
                            Text(word)
                        }
                    }
                }
                .font(.caption).foregroundStyle(.secondary)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
            }
            Spacer(minLength: 8)
            if console.canPlay {
                Button { model.play(console) } label: { Image(systemName: "play.fill") }
                    .buttonStyle(.nexus(.primary, compact: true))
                    .accessibilityLabel("Play \(console.name)")
            } else if console.canWake {
                Button { model.wake(console) } label: { Image(systemName: "power") }
                    .buttonStyle(.nexus(.secondary, compact: true))
                    .disabled(model.waking.contains(console.id))
                    .accessibilityLabel("Turn on \(console.name)")
            }
        }
        .padding(12)
        .frame(width: 280)
        .background(Theme.card, in: .rect(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(Theme.cardBorder))
        .hoverEffect(.lift)
    }
}
