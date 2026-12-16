// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

extension View {
    /// Hero art that fades into the living background instead of ending in a hard edge,
    /// with a gentle shade where the text sits.
    func heroFade() -> some View {
        mask(LinearGradient(stops: [.init(color: .black, location: 0),
                                    .init(color: .black, location: 0.5),
                                    .init(color: .black.opacity(0), location: 0.98)],
                            startPoint: .top, endPoint: .bottom))
            .overlay(LinearGradient(stops: [.init(color: .clear, location: 0.35),
                                            .init(color: .black.opacity(0.35), location: 0.78),
                                            .init(color: .clear, location: 1)],
                                    startPoint: .top, endPoint: .bottom))
    }
}

/// The first page of Home's hero: what you played last, resumed with one press
/// (focus starts on Resume when you pick up a controller).
struct ResumeHeroCard: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.padPush) private var push
    let last: LastPlayed
    let compact: Bool
    var greeting: String?

    private var console: Console? {
        last.kind == .console ? model.consoles.first { $0.id == last.consoleId } : nil
    }

    private var art: String {
        guard let game = last.game else { return "" }
        return compact ? game.posterArt : game.backdropArt
    }

    var body: some View {
        let health = model.connectionHealth(console: last.kind == .console
            ? (console ?? Console(id: last.consoleId, name: last.consoleName, powerState: "", consoleType: "",
                                  wirelessWarning: false, remoteManagement: true))
            : nil)
        ZStack(alignment: .bottomLeading) {
            Color.clear
                .overlay {
                    if art.isEmpty {
                        Image(systemName: "xbox.logo")
                            .font(.system(size: 120, weight: .light))
                            .foregroundStyle(.white.opacity(0.12))
                    } else {
                        Art(url: art, width: compact ? 600 : 1400)
                    }
                }
                .clipped()
                .heroFade()
            VStack(alignment: .leading, spacing: 10) {
                if let greeting {
                    Text(greeting).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                }
                Label("Jump back in", systemImage: "arrow.uturn.backward")
                    .font(.caption.weight(.heavy))
                    .textCase(.uppercase)
                    .tracking(1.4)
                    .foregroundStyle(Theme.accentBright)
                Text(last.title).font(compact ? .title.bold() : .largeTitle.bold()).lineLimit(2)
                Text(last.subtitle).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                HStack(spacing: 8) {
                    ConnectionDot(health: health)
                    Text("\(health.text) · \(model.prefs.smoothnessLabel)\(model.prefs.frameRate == 30 ? " · 30 fps" : "")")
                        .lineLimit(1)
                }
                .font(.footnote.weight(.medium))
                .foregroundStyle(health.level == .good || health.level == .unknown ? Color.primary.opacity(0.8) : health.color)
                HStack(spacing: 10) {
                    Button { model.resume(last) } label: {
                        Label("Resume", systemImage: "play.fill").frame(minWidth: 110)
                    }
                    .buttonStyle(NexusButtonStyle(kind: .primary, padPriority: 1))
                    if let game = last.game {
                        Button { push(game) } label: {
                            Label("Details", systemImage: "info.circle")
                        }
                        .buttonStyle(.nexus(.glass))
                    }
                }
                .padding(.top, 4)
            }
            .padding(.horizontal, 20)
            .padding(.bottom, 44)
        }
        .accessibilityElement(children: .contain)
    }
}

// MARK: - Friends

/// Who's online and what they're playing. A (or a tap) starts their game when you have
/// it, on your console or in the cloud; otherwise it opens their profile. X opens the
/// profile either way.
struct FriendsStrip: View {
    @EnvironmentObject private var model: AppModel

    var body: some View {
        let online = model.onlineFriends
        if !online.isEmpty {
            let joinable = Set(online.filter { model.joinTarget(for: $0) != nil }.map(\.id))
            let ordered = online.sorted {
                let a = (joinable.contains($0.id) ? 0 : 1, $0.playingTitleId.isEmpty ? 1 : 0, $0.favorite ? 0 : 1)
                let b = (joinable.contains($1.id) ? 0 : 1, $1.playingTitleId.isEmpty ? 1 : 0, $1.favorite ? 0 : 1)
                return a < b
            }
            let playing = online.filter { !$0.playingTitleId.isEmpty }.count
            Shelf(title: "Friends online",
                  subtitle: playing > 0 ? "\(online.count) online · \(playing) in a game" : "\(online.count) online") {
                ForEach(ordered.prefix(30)) { friend in
                    FriendTile(friend: friend, joinable: joinable.contains(friend.id))
                }
            }
        }
    }
}

struct FriendTile: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.padPush) private var push
    let friend: Friend
    let joinable: Bool

    private static let size = CGSize(width: 250, height: 128)

    var body: some View {
        let game = model.playingGame(of: friend)
        Button(action: open) {
            ZStack(alignment: .bottomLeading) {
                if let game {
                    Art(url: game.backdropArt.isEmpty ? game.posterArt : game.backdropArt, width: 280)
                        .frame(width: Self.size.width, height: Self.size.height)
                        .clipped()
                        .overlay(LinearGradient(colors: [.black.opacity(0.1), .black.opacity(0.82)],
                                                startPoint: .top, endPoint: .bottom))
                } else {
                    LinearGradient(colors: [Theme.tileHigh, Theme.tile], startPoint: .topLeading, endPoint: .bottomTrailing)
                }
                VStack(alignment: .leading, spacing: 9) {
                    HStack(spacing: 10) {
                        Avatar(url: friend.picture, size: 40, online: true)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(friend.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                            Text(friend.presence.isEmpty ? "Online" : friend.presence)
                                .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                    if joinable {
                        Label("Play together", systemImage: "play.fill")
                            .font(.caption.weight(.bold))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(Theme.accent, in: .rect(cornerRadius: Metrics.compactButtonRadius, style: .continuous))
                            .foregroundStyle(.white)
                    }
                }
                .padding(12)
            }
            .frame(width: Self.size.width, height: Self.size.height, alignment: .bottomLeading)
            .clipShape(.rect(cornerRadius: Metrics.tileRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Metrics.tileRadius, style: .continuous).strokeBorder(Theme.cardBorder))
            .contentShape(.rect)
        }
        .buttonStyle(TileStyle())
        .padFocusable(radius: Metrics.tileRadius, secondary: { push(friend) }, action: open)
        .hoverEffect(.lift)
        .contextMenu {
            if joinable {
                Button { model.join(friend) } label: { Label("Play together", systemImage: "play.fill") }
            }
            Button { push(friend) } label: { Label("View profile", systemImage: "person.crop.circle") }
        }
        .accessibilityLabel("\(friend.name), \(friend.presence)")
        .accessibilityHint(joinable ? "Starts their game" : "Opens their profile")
    }

    private func open() {
        if joinable { model.join(friend) } else { push(friend) }
    }
}

/// The press scale for custom tiles.
private struct TileStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .brightness(configuration.isPressed ? -0.04 : 0)
            .animation(.snappy(duration: 0.18), value: configuration.isPressed)
    }
}
