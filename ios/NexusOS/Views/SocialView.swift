// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

struct SocialView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.padPush) private var push
    @Binding var showSettings: Bool
    @State private var section = Section.friends

    enum Section: String, CaseIterable, Identifiable {
        case friends = "Friends", achievements = "Achievements"
        var id: String { rawValue }
    }

    var body: some View {
        List {
            profileHeader
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets())
                .listRowSeparator(.hidden)
            Picker("Section", selection: $section) {
                ForEach(Section.allCases) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .padPicker($section, Section.allCases)
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)

            switch section {
            case .friends: friends
            case .achievements: achievements
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.background)
        .navigationTitle("Social")
        .accessibilityIdentifier("socialView")
        .refreshable { model.refreshSocial() }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) { AccountButton(showSettings: $showSettings) }
        }
        .onAppear { if model.friends.isEmpty { model.refreshSocial() } }
    }

    private var profileHeader: some View {
        HStack(spacing: 16) {
            Avatar(url: model.profile.picture, size: 72)
            VStack(alignment: .leading, spacing: 4) {
                Text(model.profile.gamertag.isEmpty ? "Your profile" : model.profile.gamertag)
                    .font(.title2.bold())
                HStack(spacing: 14) {
                    Label("\(model.titleProgress.reduce(0) { $0 + $1.gamerscore })", systemImage: "trophy.fill")
                    Label("\(model.onlineFriends.count) online", systemImage: "person.2.fill")
                }
                .font(.subheadline)
                .foregroundStyle(.secondary)
            }
            Spacer()
        }
        .padding(18)
        .background(
            LinearGradient(colors: [Theme.accent.opacity(0.55), Theme.tile], startPoint: .topLeading, endPoint: .bottomTrailing),
            in: .rect(cornerRadius: Metrics.cardRadius, style: .continuous)
        )
        .overlay(RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous).strokeBorder(Theme.cardBorder))
        .padding(.vertical, 8)
    }

    @ViewBuilder private var friends: some View {
        if model.friends.isEmpty {
            Text("Friends you follow on Xbox appear here.").foregroundStyle(.secondary)
        } else {
            ForEach(model.friends) { friend in
                NavigationLink(value: friend) { FriendRow(friend: friend) }
                    .padFocusable(radius: 10, lift: PadLift.none) { push(friend) }
            }
        }
    }

    @ViewBuilder private var achievements: some View {
        if model.titleProgress.isEmpty {
            Text("Games you've played and your achievement progress appear here.").foregroundStyle(.secondary)
        } else {
            ForEach(model.titleProgress) { title in
                NavigationLink(value: title) { TitleProgressRow(title: title) }
                    .padFocusable(radius: 10, lift: PadLift.none) { push(title) }
            }
        }
    }
}

struct FriendRow: View {
    @EnvironmentObject private var model: AppModel
    let friend: Friend

    var body: some View {
        HStack(spacing: 12) {
            Avatar(url: friend.picture, size: 44, online: friend.online)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 4) {
                    Text(friend.name).font(.body.weight(.semibold))
                    if friend.favorite { Image(systemName: "star.fill").font(.caption2).foregroundStyle(.yellow) }
                }
                Text(friend.presence.isEmpty ? (friend.online ? "Online" : "Offline") : friend.presence)
                    .font(.subheadline)
                    .foregroundStyle(friend.online ? Theme.accentBright : .secondary)
                    .lineLimit(1)
            }
            Spacer()
            if let game = model.game(xboxTitleId: friend.playingTitleId) {
                Art(url: game.posterArt, width: 30).frame(width: 30, height: 45).clipShape(.rect(cornerRadius: 4))
            }
        }
    }
}

struct TitleProgressRow: View {
    let title: TitleProgress

    var body: some View {
        HStack(spacing: 12) {
            Art(url: title.image, width: 52).frame(width: 52, height: 52).clipShape(.rect(cornerRadius: 6))
            VStack(alignment: .leading, spacing: 4) {
                Text(title.name).font(.body.weight(.semibold)).lineLimit(1)
                ProgressView(value: Double(title.percent), total: 100).tint(Theme.accentBright)
                Text("\(title.achieved)/\(title.total) achievements · \(title.gamerscore) G")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 4)
    }
}

struct AchievementsView: View {
    @EnvironmentObject private var model: AppModel
    let title: TitleProgress
    @State private var showLocked = true

    var body: some View {
        let list = model.achievements[title.id]
        List {
            Section {
                TitleProgressRow(title: title)
                Toggle("Show locked", isOn: $showLocked)
            }
            if let list {
                ForEach(list.filter { showLocked || $0.unlocked }) { a in
                    HStack(alignment: .top, spacing: 12) {
                        Art(url: a.icon, width: 56)
                            .frame(width: 56, height: 56)
                            .clipShape(.rect(cornerRadius: 8))
                            .saturation(a.unlocked ? 1 : 0)
                            .opacity(a.unlocked ? 1 : 0.6)
                        VStack(alignment: .leading, spacing: 3) {
                            HStack {
                                Text(a.secret && !a.unlocked ? "Secret achievement" : a.name).font(.body.weight(.semibold))
                                Spacer()
                                Text("\(a.gamerscore) G").font(.caption.bold()).foregroundStyle(Theme.accentBright)
                            }
                            Text(a.secret && !a.unlocked ? "Keep playing to find out." : a.details)
                                .font(.subheadline).foregroundStyle(.secondary)
                            if let date = a.unlockedAt, a.unlocked {
                                Text("Unlocked \(date.formatted(date: .abbreviated, time: .omitted))")
                                    .font(.caption).foregroundStyle(.tertiary)
                            }
                        }
                    }
                    .padding(.vertical, 4)
                }
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.background)
        .navigationTitle(title.name)
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { model.loadAchievements(for: title.id) }
    }
}

struct FriendView: View {
    @EnvironmentObject private var model: AppModel
    let friend: Friend

    var body: some View {
        ScrollView {
            VStack(spacing: 16) {
                Avatar(url: friend.picture, size: 120, online: friend.online)
                Text(friend.name).font(.title.bold())
                if !friend.displayName.isEmpty && friend.displayName != friend.name {
                    Text(friend.displayName).foregroundStyle(.secondary)
                }
                Text(friend.presence).font(.headline).foregroundStyle(friend.online ? Theme.accentBright : .secondary)
                if friend.gamerscore > 0 {
                    Label("\(friend.gamerscore) Gamerscore", systemImage: "trophy.fill").foregroundStyle(.secondary)
                }
                if !friend.bio.isEmpty {
                    Text(friend.bio).multilineTextAlignment(.center).foregroundStyle(.secondary).padding(.horizontal)
                }
                if let game = model.playingGame(of: friend) {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Playing now").font(.headline)
                        PadLink(value: game, radius: 8) {
                            HStack(spacing: 12) {
                                Art(url: game.posterArt, width: 60).frame(width: 60, height: 90).clipShape(.rect(cornerRadius: 8))
                                VStack(alignment: .leading) {
                                    Text(game.name).font(.headline)
                                    Text(model.cloudVersion(of: game) != nil ? "Available on Cloud Gaming" : "Installed on your Xbox")
                                        .font(.subheadline).foregroundStyle(.secondary)
                                }
                                Spacer()
                                Image(systemName: "chevron.right").foregroundStyle(.tertiary)
                            }
                            .padding(12)
                            .background(Theme.card, in: .rect(cornerRadius: 8))
                        }
                        if model.joinTarget(for: friend) != nil {
                            Button { model.join(friend) } label: {
                                Label("Play together", systemImage: "person.2.fill")
                            }
                            .buttonStyle(NexusButtonStyle(kind: .primary, fullWidth: true, padPriority: 1))
                            Text("Starts \(game.name) for you. Join \(friend.name) from the Xbox guide once it's running.")
                                .font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.horizontal)
                }
            }
            .padding(.vertical, 24)
            .frame(maxWidth: 600)
            .frame(maxWidth: .infinity)
        }
        .background(Theme.background)
        .navigationBarTitleDisplayMode(.inline)
    }
}
