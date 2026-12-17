// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

struct GameDetailView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    @EnvironmentObject private var layouts: TouchLayoutStore
    @Environment(\.horizontalSizeClass) private var sizeClass
    let game: Game
    @State private var expanded = false

    private var progress: TitleProgress? {
        model.titleProgress.first { $0.id == game.xboxTitleId && !game.xboxTitleId.isEmpty }
    }

    var body: some View {
        GeometryReader { geo in
            let compact = sizeClass != .regular
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    header(width: geo.size.width, compact: compact)
                    VStack(alignment: .leading, spacing: 22) {
                        actions
                        connectionLines
                        if !controllers.hasController {
                            inputNote
                        }
                        friendsPlaying
                        if let progress {
                            PadLink(value: progress, radius: 8) { progressCard(progress) }
                        }
                        if !game.features.isEmpty { features }
                        if !game.gallery.isEmpty { gallery(compact: compact) }
                        about
                    }
                    .padding(.horizontal)
                    .frame(maxWidth: 900, alignment: .leading)
                }
                .padding(.bottom, 32)
            }
            .ignoresSafeArea(edges: .top)
            .accessibilityIdentifier("gameDetail")
        }
        .background(Theme.background)
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.hidden, for: .navigationBar)
        .onAppear {
            model.fetchLogo(game)
            model.checkNetwork()
            if !model.consoles(with: game).isEmpty { model.getReady() }
            layouts.load(for: game)
        }
        .toolbar {
            Button { model.toggleFavourite(game) } label: {
                Image(systemName: model.isFavourite(game) ? "heart.fill" : "heart")
            }
            .accessibilityLabel(model.isFavourite(game) ? "Remove from favourites" : "Add to favourites")
        }
    }

    private func header(width: CGFloat, compact: Bool) -> some View {
        ZStack(alignment: .bottomLeading) {
            Art(url: game.backdropArt, width: width)
                .frame(width: width, height: compact ? width * 0.75 : min(480, width * 0.45))
                .clipped()
            LinearGradient(colors: [.clear, Theme.background], startPoint: .center, endPoint: .bottom)
            HStack(alignment: .bottom, spacing: 16) {
                Art(url: game.posterArt, width: 120)
                    .frame(width: compact ? 96 : 130, height: compact ? 144 : 195)
                    .clipShape(.rect(cornerRadius: 6))
                    .shadow(radius: 12)
                VStack(alignment: .leading, spacing: 4) {
                    Text(game.name).font(compact ? .title2.bold() : .largeTitle.bold()).lineLimit(3)
                    Text([game.publisher, game.year].filter { !$0.isEmpty }.joined(separator: " · "))
                        .font(.subheadline).foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal)
            .offset(y: 24)
        }
        .padding(.bottom, 24)
    }

    /// Where this game can be played: on each console it's installed on (Remote Play,
    /// the console starts the game) and in the cloud when Game Pass streams it.
    private var actions: some View {
        let cloud = model.cloudAvailable ? model.cloudVersion(of: game) : nil
        let consoles = model.consoles(with: game)
        return VStack(spacing: 10) {
            ForEach(Array(consoles.enumerated()), id: \.element.id) { i, console in
                PlayOptionButton(
                    title: consoles.count == 1 && cloud == nil ? "Play" : "Play on \(console.name)",
                    detail: consoleDetail(console),
                    systemImage: console.symbol,
                    prominent: i == 0,
                    busy: model.waking.contains(console.id)
                ) { model.play(game, on: console) }
                .disabled(!console.canPlay)
            }
            if let cloud {
                PlayOptionButton(
                    title: consoles.isEmpty ? "Play" : "Play from the cloud",
                    detail: model.network.quality == .poor ? "Xbox Cloud Gaming · weak connection" : "Xbox Cloud Gaming",
                    systemImage: "cloud.fill",
                    prominent: consoles.isEmpty
                ) { model.play(cloud) }
                .keyboardShortcut(.defaultAction)
            }
            if consoles.isEmpty && cloud == nil {
                Label("Install this game on your Xbox to play it with Remote Play.", systemImage: "xbox.logo")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(14)
                    .card(radius: Metrics.tileRadius)
            }
        }
        .frame(maxWidth: 560)
    }

    private func consoleDetail(_ console: Console) -> String {
        let state = console.isOn ? "Ready" : console.isAsleep ? "Wakes from sleep" : "Turned off"
        return "Remote Play · \(state)"
    }

    /// The pre-launch check: how the connection to the cloud looks right now.
    /// A quick health check for each place you could play this: green, amber or red,
    /// from the network now and how your last session there went.
    @ViewBuilder private var connectionLines: some View {
        let consoles = Array(model.consoles(with: game).filter { $0.canPlay || $0.canWake }.prefix(2))
        let cloud = model.cloudVersion(of: game) != nil
        if !consoles.isEmpty || cloud {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(consoles, id: \.id) { console in
                    ConnectionLabel(health: model.connectionHealth(console: console), place: console.name)
                }
                if cloud {
                    ConnectionLabel(health: model.connectionHealth(console: nil), place: consoles.isEmpty ? nil : "Cloud")
                }
            }
        }
    }

    /// Which touch layout will appear without a controller.
    private var inputNote: some View {
        let layout = layouts.active(for: "game.\(game.id)", game: game)
        let text: String = switch layout.source {
        case .researched: "A touch layout made for this game will appear. It switches as you play, like on foot and driving."
        case .community: "Touch layout made for this game\(layout.author.isEmpty ? "" : " by \(layout.author)") will appear."
        case .custom: "Your own touch layout for this game will appear."
        case .official: "Xbox's own touch layout for this game will appear."
        case .builtin: game.touchReady
            ? "Xbox's own touch layout for this game loads when it starts. If it can't, NexusOS shows its \(layout.name.lowercased()) layout."
            : "Best with a controller. NexusOS shows its \(layout.name.lowercased()) touch layout if none is connected."
        }
        return Label(text, systemImage: layout.source == .builtin ? "gamecontroller" : "hand.tap.fill")
            .font(.footnote)
            .foregroundStyle(.secondary)
    }

    @ViewBuilder private var friendsPlaying: some View {
        let playing = model.friends.filter { $0.online && !game.xboxTitleId.isEmpty && $0.playingTitleId == game.xboxTitleId }
        if !playing.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                Text("Friends playing now").font(.headline)
                ScrollView(.horizontal) {
                    HStack(spacing: 14) {
                        ForEach(playing) { f in
                            PadLink(value: f) {
                                VStack(spacing: 6) {
                                    Avatar(url: f.picture, size: 48)
                                    Text(f.name).font(.caption).lineLimit(1).frame(width: 72)
                                }
                            }
                        }
                    }
                }
                .scrollClipDisabled()
                .scrollIndicators(.hidden)
            }
        }
    }

    private func progressCard(_ p: TitleProgress) -> some View {
        HStack(spacing: 14) {
            ZStack {
                Circle().stroke(.white.opacity(0.12), lineWidth: 6)
                Circle().trim(from: 0, to: Double(p.percent) / 100)
                    .stroke(Theme.accentBright, style: StrokeStyle(lineWidth: 6, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                Text("\(p.percent)%").font(.caption.bold())
            }
            .frame(width: 52, height: 52)
            VStack(alignment: .leading, spacing: 2) {
                Text("Achievements").font(.headline)
                Text("\(p.achieved) of \(p.total) · \(p.gamerscore)/\(p.totalGamerscore) G")
                    .font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer()
            Image(systemName: "chevron.right").foregroundStyle(.tertiary)
        }
        .padding(14)
        .background(Theme.card, in: .rect(cornerRadius: 8))
    }

    private var features: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(game.features, id: \.self) { f in
                    Text(f).font(.caption.weight(.medium))
                        .padding(.horizontal, 10).padding(.vertical, 6)
                        .background(Theme.tile, in: .rect(cornerRadius: 4))
                }
            }
        }
        .scrollClipDisabled()
        .scrollIndicators(.hidden)
    }

    private func gallery(compact: Bool) -> some View {
        let w: CGFloat = compact ? 280 : 420
        return ScrollView(.horizontal) {
            LazyHStack(spacing: 10) {
                ForEach(game.gallery, id: \.self) { url in
                    Art(url: url, width: w)
                        .frame(width: w, height: w * 9 / 16)
                        .clipShape(.rect(cornerRadius: 6))
                }
            }
            .scrollTargetLayout()
        }
        .scrollClipDisabled()
        .scrollIndicators(.hidden)
        .scrollTargetBehavior(.viewAligned)
    }

    @ViewBuilder private var about: some View {
        let text = game.details.isEmpty ? game.summary : game.details
        if !text.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Text("About").font(.title3.bold())
                Text(text)
                    .font(.body)
                    .foregroundStyle(.secondary)
                    .lineLimit(expanded ? nil : 5)
                Button(expanded ? "Less" : "More") { withAnimation { expanded.toggle() } }
                    .font(.subheadline.weight(.semibold))
                    .padButtonStyle(.automatic, radius: 8)
            }
            if !game.developer.isEmpty {
                LabeledContent("Developer", value: game.developer).font(.subheadline)
            }
        }
    }
}
