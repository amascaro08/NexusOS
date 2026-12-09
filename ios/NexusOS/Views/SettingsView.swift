// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

struct SettingsView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var confirmSignOut = false

    /// 1440p is offered where it can be seen: iPad and wide windows.
    private var resolutions: [(String, String)] {
        var list = [("p720", "720p"), ("p1080", "1080p")]
        if UIDevice.current.userInterfaceIdiom == .pad || sizeClass == .regular {
            list.append(("p1440", "1440p"))
        }
        return list
    }

    var body: some View {
        Form {
            Section {
                Picker("Resolution", selection: $model.prefs.resolution) {
                    ForEach(resolutions, id: \.0) { Text($0.1).tag($0.0) }
                }
                Picker("Bitrate", selection: $model.prefs.bitrateKbps) {
                    Text("Automatic").tag(0)
                    Text("15 Mbps").tag(15_000)
                    Text("25 Mbps").tag(25_000)
                    Text("30 Mbps").tag(30_000)
                    Text("40 Mbps").tag(40_000)
                }
            } header: {
                Text("Picture")
            } footer: {
                Text("Your console decides what it finally sends. A lower bitrate can steady a weak Wi-Fi connection.")
            }

            Section {
                Toggle("Get ready when My Xbox is open", isOn: $model.prefs.getReady)
                Toggle("High-quality video profile", isOn: $model.prefs.highProfile)
                Toggle("Faster loss recovery on home Wi-Fi", isOn: $model.prefs.fastLocalRecovery)
            } header: {
                Text("Connection")
            } footer: {
                Text("The last two are experimental. If your console refuses the high-quality profile, NexusOS retries with the standard one.")
            }

            Section {
                Picker("On-screen controller", selection: $model.prefs.touchControls) {
                    ForEach(TouchControlsMode.allCases) { Text($0.label).tag($0) }
                }
                if model.prefs.touchControls != .off {
                    LabeledContent("Opacity") {
                        Slider(value: $model.prefs.touchOpacity, in: 0.2...1)
                            .frame(maxWidth: 220)
                    }
                    LabeledContent("Size") {
                        Slider(value: $model.prefs.touchScale, in: 0.75...1.3)
                            .frame(maxWidth: 220)
                    }
                }
                Toggle("Split the screen at the fold", isOn: $model.prefs.foldSplit)
            } header: {
                Text("Touch and fold")
            } footer: {
                Text("On a half-folded iPhone Duo the game plays on the top half and the controls sit on the bottom half. Games with their own touch layouts are marked with a hand.")
            }

            Section {
                Toggle("Only games I can play", isOn: $model.prefs.ownedOnly)
            } header: {
                Text("Cloud Gaming")
            } footer: {
                Text("Hides games your account isn't entitled to stream.")
            }

            Section("Display") {
                Toggle("Show stream statistics", isOn: $model.prefs.showStats)
                Toggle("Haptic feedback", isOn: $model.prefs.hapticFeedback)
            }

            Section("Account") {
                if !model.profile.gamertag.isEmpty {
                    HStack(spacing: 12) {
                        Avatar(url: model.profile.picture, size: 40)
                        VStack(alignment: .leading) {
                            Text(model.profile.gamertag).font(.headline)
                            Text("Signed in with Microsoft").font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
                Button("Sign out", role: .destructive) { confirmSignOut = true }
            }

            Section("About") {
                LabeledContent("App", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")
                LabeledContent("Engine", value: model.engineVersion)
            }
        }
        .navigationTitle("Settings")
        .confirmationDialog("Sign out of NexusOS?", isPresented: $confirmSignOut) {
            Button("Sign out", role: .destructive) { model.signOut() }
        }
    }
}
