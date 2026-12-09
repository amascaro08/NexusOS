// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

struct RootView: View {
    @EnvironmentObject private var model: AppModel

    var body: some View {
        Group {
            switch model.auth {
            case .unknown:
                ProgressView().controlSize(.large)
            case .signedOut, .code, .working:
                SignInView()
            case .signedIn:
                MainTabs()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.background.ignoresSafeArea())
        .animation(.smooth, value: model.auth)
        .fullScreenCover(item: $model.streaming) { target in
            StreamScreen(target: target)
                .environmentObject(model)
                .environmentObject(model.controllers)
        }
    }
}

/// The same sections as the Linux dashboard. Phones get a tab bar; iPad, wide windows
/// and an unfolded iPhone Duo get a sidebar (the system adapts the same tabs).
struct MainTabs: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.horizontalSizeClass) private var sizeClass
    @SceneStorage("tab") private var tab = "home"
    @State private var showSettings = false

    var body: some View {
        TabView(selection: $tab) {
            Tab("Home", systemImage: "house.fill", value: "home") {
                section { HomeView(showSettings: $showSettings) }
            }
            Tab("Cloud Gaming", systemImage: "cloud.fill", value: "cloud") {
                section { CloudView(showSettings: $showSettings) }
            }
            Tab("My Xbox", systemImage: "xbox.logo", value: "xbox") {
                section { MyXboxView(showSettings: $showSettings) }
            }
            Tab("Social", systemImage: "person.2.fill", value: "social") {
                section { SocialView(showSettings: $showSettings) }
            }
            Tab("Settings", systemImage: "gearshape.fill", value: "settings") {
                NavigationStack { SettingsView() }
            }
            .defaultVisibility(.hidden, for: .tabBar)
            Tab(value: "search", role: .search) {
                section { SearchView() }
            }
        }
        .tabViewStyle(.sidebarAdaptable)
        .sheet(isPresented: $showSettings) {
            NavigationStack {
                SettingsView()
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { showSettings = false }
                        }
                    }
            }
            .environmentObject(model)
            .presentationDragIndicator(.visible)
        }
    }

    private func section<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        NavigationStack {
            content()
                .navigationDestination(for: Game.self) { GameDetailView(game: $0) }
                .navigationDestination(for: TitleProgress.self) { AchievementsView(title: $0) }
                .navigationDestination(for: Friend.self) { FriendView(friend: $0) }
        }
    }
}
