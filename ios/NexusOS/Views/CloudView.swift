// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

/// Cloud Gaming: the whole catalogue as a filterable poster grid.
struct CloudView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var layouts: TouchLayoutStore
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Binding var showSettings: Bool
    @State private var filter = Filter.all

    enum Filter: Hashable {
        case all, recent, favourites, touch, category(String)
    }

    private var shown: [Game] {
        switch filter {
        case .all: model.games
        case .recent: model.recentGames
        case .favourites: model.favouriteGames
        case .touch: model.games.filter { layouts.hasCommunityLayout($0) }
        case .category(let c): model.games.filter { $0.categories.contains(c) }
        }
    }

    var body: some View {
        GeometryReader { geo in
            let compact = sizeClass != .regular
            let width: CGFloat = compact ? max(100, (geo.size.width - 32 - 24) / 3) : 150
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    filters
                    if model.games.isEmpty {
                        emptyState.padding(.horizontal)
                    } else if shown.isEmpty {
                        NoticeCard(systemImage: "line.3.horizontal.decrease.circle",
                                   title: "Nothing here yet",
                                   message: filter == .favourites
                                       ? "Long-press a game and add it to favourites."
                                       : "Try another filter.")
                            .padding(.horizontal)
                    } else {
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: width, maximum: width + 40), spacing: 12)],
                                  alignment: .leading, spacing: 18) {
                            ForEach(shown) { game in
                                PosterLink(game: game, width: width)
                            }
                        }
                        .padding(.horizontal)
                    }
                }
                .padding(.vertical)
            }
        }
        .background(Theme.background)
        .navigationTitle("Cloud Gaming")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                if model.libraryLoading {
                    ProgressView()
                } else {
                    Button { model.refreshLibrary() } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                        .keyboardShortcut("r", modifiers: .command)
                }
            }
            ToolbarItem(placement: .topBarTrailing) { AccountButton(showSettings: $showSettings) }
        }
        .refreshable { model.refreshLibrary() }
        .onAppear { if model.games.isEmpty { model.refreshLibrary() } }
    }

    private var filters: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                Chip(title: "All \(model.games.count)", selected: filter == .all) { filter = .all }
                if !model.recentGames.isEmpty {
                    Chip(title: "Recent", systemImage: "clock", selected: filter == .recent) { filter = .recent }
                }
                Chip(title: "Favourites", systemImage: "heart", selected: filter == .favourites) { filter = .favourites }
                Chip(title: "Touch", systemImage: "hand.tap", selected: filter == .touch) { filter = .touch }
                ForEach(model.categories, id: \.self) { c in
                    Chip(title: c, selected: filter == .category(c)) { filter = .category(c) }
                }
            }
            .padding(.horizontal)
        }
        .scrollClipDisabled()
        .scrollIndicators(.hidden)
    }

    @ViewBuilder private var emptyState: some View {
        if model.libraryLoading {
            ProgressView("Loading your cloud games…").frame(maxWidth: .infinity, minHeight: 240)
        } else if !model.cloudAvailable {
            NoticeCard(systemImage: "cloud",
                       title: "Cloud gaming isn't available",
                       message: "Xbox Cloud Gaming needs Game Pass Ultimate in a supported region. Remote Play to your own console still works.")
        } else {
            NoticeCard(systemImage: "exclamationmark.icloud",
                       title: "Couldn't load your games",
                       message: model.lastError ?? "Check your connection and try again.",
                       action: ("Try again", { model.refreshLibrary() }))
        }
    }
}

/// Search across the cloud catalogue.
struct SearchView: View {
    /// The old system search tab (for the UI tests that compare the two).
    static var legacyTab: Bool { UserDefaults.standard.bool(forKey: "legacySearchTab") }
    /// The system search tab: on iPad (regular width), or on iPhone with -legacySearchTab.
    static func systemTab(_ sizeClass: UserInterfaceSizeClass?) -> Bool {
        legacyTab || sizeClass == .regular
    }

    @EnvironmentObject private var model: AppModel
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var query = ""

    private var results: [Game] {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { return [] }
        let consoleOnly = model.consoleGames.filter { model.cloudVersion(of: $0) == nil }
        return (model.games + consoleOnly).filter {
            $0.name.localizedCaseInsensitiveContains(q)
                || $0.publisher.localizedCaseInsensitiveContains(q)
                || $0.categories.contains { $0.localizedCaseInsensitiveContains(q) }
        }
    }

    var body: some View {
        let width: CGFloat = sizeClass == .regular ? 140 : 104
        ScrollView {
            if query.isEmpty {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Browse").font(.title3.bold())
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 10)], spacing: 10) {
                        ForEach(model.categories, id: \.self) { c in
                            Button { query = c } label: {
                                Text(c).font(.subheadline.weight(.semibold))
                                    .frame(maxWidth: .infinity, minHeight: 56)
                                    .background(Theme.tile, in: .rect(cornerRadius: 6))
                            }
                            .padButtonStyle(.plain)
                        }
                    }
                }
                .padding()
            } else if results.isEmpty {
                ContentUnavailableView.search(text: query)
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: width), spacing: 12)], spacing: 18) {
                    ForEach(results) { game in
                        PosterLink(game: game, width: width)
                    }
                }
                .padding()
            }
        }
        .background(Theme.background)
        .navigationTitle("Search")
        .searchable(text: $query,
                    placement: Self.systemTab(sizeClass) ? .automatic : .navigationBarDrawer(displayMode: .always),
                    prompt: "Games, publishers, genres")
    }
}
