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
                HomeView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.black.ignoresSafeArea())
        .animation(.smooth, value: model.auth)
        .fullScreenCover(item: $model.playing) { console in
            StreamScreen(console: console)
                .environmentObject(model)
                .environmentObject(model.controllers)
        }
    }
}

/// Phone-width (compact) layouts get tabs; iPad and wide windows get a sidebar.
struct HomeView: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var section: Section? = .consoles

    enum Section: Hashable { case consoles, settings }

    var body: some View {
        if sizeClass == .regular {
            NavigationSplitView {
                List(selection: $section) {
                    Label("My Xbox", systemImage: "gamecontroller.fill").tag(Section.consoles)
                    Label("Settings", systemImage: "gearshape.fill").tag(Section.settings)
                }
                .navigationTitle("NexusOS")
            } detail: {
                NavigationStack {
                    switch section ?? .consoles {
                    case .consoles: ConsolesView()
                    case .settings: SettingsView()
                    }
                }
            }
        } else {
            TabView {
                NavigationStack { ConsolesView() }
                    .tabItem { Label("My Xbox", systemImage: "gamecontroller.fill") }
                NavigationStack { SettingsView() }
                    .tabItem { Label("Settings", systemImage: "gearshape.fill") }
            }
        }
    }
}
