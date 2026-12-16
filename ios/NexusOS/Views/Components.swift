// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

/// Remote art with a soft placeholder. The CDN resizes store images to what we draw.
struct Art: View {
    let url: String
    var width: CGFloat = 300
    var contentMode: ContentMode = .fill

    var body: some View {
        AsyncImage(url: sizedArt(url, width: width), transaction: Transaction(animation: .easeOut(duration: 0.25))) { phase in
            switch phase {
            case .success(let image):
                image.resizable().aspectRatio(contentMode: contentMode)
            default:
                LinearGradient(colors: [Theme.tile, Theme.tileHigh], startPoint: .topLeading, endPoint: .bottomTrailing)
                    .overlay {
                        Image(systemName: "gamecontroller")
                            .font(.title2)
                            .foregroundStyle(.white.opacity(0.18))
                    }
            }
        }
    }
}

/// Portrait game card (2:3 Game Pass poster).
struct PosterCard: View {
    @EnvironmentObject private var model: AppModel
    let game: Game
    var width: CGFloat = 132
    var showTitle = true

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Art(url: game.posterArt, width: width)
                .frame(width: width, height: width * 1.5)
                .clipShape(.rect(cornerRadius: Metrics.posterRadius))
                .overlay(alignment: .topTrailing) {
                    if model.isFavourite(game) {
                        Image(systemName: "heart.fill")
                            .font(.caption2)
                            .padding(6)
                            .background(.black.opacity(0.55), in: .circle)
                            .padding(6)
                    }
                }
                .overlay(RoundedRectangle(cornerRadius: Metrics.posterRadius).stroke(.white.opacity(0.08)))
            if showTitle {
                Text(game.name.isEmpty ? "Loading game" : game.name)
                    .redacted(reason: game.name.isEmpty ? .placeholder : [])
                    .font(.footnote.weight(.medium))
                    .lineLimit(1)
                    .frame(width: width, alignment: .leading)
            }
        }
        .contentShape(.rect)
        .hoverEffect(.lift)
        .contextMenu {
            Button { model.play(game) } label: { Label("Play", systemImage: "play.fill") }
            Button { model.toggleFavourite(game) } label: {
                model.isFavourite(game)
                    ? Label("Remove from favourites", systemImage: "heart.slash")
                    : Label("Add to favourites", systemImage: "heart")
            }
        } preview: {
            Art(url: game.bannerArt, width: 600).frame(width: 360, height: 200)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(game.name)
    }
}

/// A titled horizontal shelf.
struct Shelf<Content: View>: View {
    let title: String
    var subtitle: String? = nil
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.title3.bold())
                if let subtitle {
                    Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal)
            ScrollView(.horizontal) {
                LazyHStack(alignment: .top, spacing: 12) { content }
                    .scrollTargetLayout()
                    .padding(.horizontal)
            }
            // A focused tile grows past the row's edges; don't cut it off.
            .scrollClipDisabled()
            .scrollIndicators(.hidden)
            .scrollTargetBehavior(.viewAligned)
        }
    }
}

struct GameShelf: View {
    let title: String
    var subtitle: String? = nil
    let games: [Game]
    var width: CGFloat = 132

    var body: some View {
        Shelf(title: title, subtitle: subtitle) {
            ForEach(games) { game in
                PosterLink(game: game, width: width)
            }
        }
    }
}

struct Avatar: View {
    let url: String
    var size: CGFloat = 44
    var online: Bool? = nil

    var body: some View {
        Art(url: url, width: size)
            .frame(width: size, height: size)
            .clipShape(.circle)
            .overlay(Circle().stroke(.white.opacity(0.1)))
            .overlay(alignment: .bottomTrailing) {
                if let online {
                    Circle()
                        .fill(online ? Theme.accentBright : Color.gray)
                        .frame(width: size * 0.28, height: size * 0.28)
                        .overlay(Circle().stroke(Theme.background, lineWidth: 2))
                }
            }
    }
}

struct Chip: View {
    let title: String
    var systemImage: String? = nil
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if let systemImage { Image(systemName: systemImage) }
                Text(title)
            }
            .font(.subheadline.weight(.semibold))
            .padding(.horizontal, 16)
            .frame(minHeight: 38)
            // Selected reads as on a console: white with dark text.
            .background(selected ? AnyShapeStyle(Color.white) : AnyShapeStyle(Theme.tile),
                        in: .rect(cornerRadius: Metrics.compactButtonRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Metrics.compactButtonRadius, style: .continuous)
                .strokeBorder(.white.opacity(selected ? 0 : 0.06)))
            .foregroundStyle(selected ? Theme.background : .primary)
            .contentShape(.rect)
        }
        .buttonStyle(PressableStyle(radius: Metrics.compactButtonRadius))
        .hoverEffect(.highlight)
    }
}

/// Large empty/notice card.
struct NoticeCard: View {
    let systemImage: String
    let title: String
    let message: String
    var action: (String, () -> Void)? = nil

    var body: some View {
        VStack(spacing: 12) {
            Image(systemName: systemImage).font(.system(size: 34)).foregroundStyle(Theme.accentBright)
            Text(title).font(.headline)
            Text(message).font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center)
            if let action {
                Button(action.0, action: action.1).buttonStyle(.nexus(.primary)).padding(.top, 4)
            }
        }
        .padding(24)
        .frame(maxWidth: .infinity)
        .card()
    }
}

/// The avatar button that opens Settings and the account sheet.
struct AccountButton: View {
    @EnvironmentObject private var model: AppModel
    @Binding var showSettings: Bool

    var body: some View {
        Button { showSettings = true } label: {
            if model.profile.picture.isEmpty {
                Image(systemName: "person.crop.circle.fill").font(.title2)
            } else {
                Avatar(url: model.profile.picture, size: 32)
            }
        }
        .accessibilityLabel("Account and settings")
        .padFocusable(radius: 18) { showSettings = true }
    }
}

/// A poster that opens the game. With a controller, X adds it to or removes it from
/// your favourites.
struct PosterLink: View {
    @EnvironmentObject private var model: AppModel
    let game: Game
    var width: CGFloat = 132

    var body: some View {
        PadLink(value: game, radius: Metrics.posterRadius, secondary: { favourite() }) {
            PosterCard(game: game, width: width)
        }
    }

    private func favourite() {
        let adding = !model.isFavourite(game)
        model.toggleFavourite(game)
        model.show(Toast(icon: adding ? "heart.fill" : "heart.slash",
                         title: adding ? "Added to favourites" : "Removed from favourites",
                         detail: game.name))
    }
}

/// The poster width that fits `columns` across the container.
func posterWidth(for width: CGFloat, compact: Bool) -> CGFloat {
    compact ? min(150, max(118, (width - 48) / 2.6)) : 160
}
