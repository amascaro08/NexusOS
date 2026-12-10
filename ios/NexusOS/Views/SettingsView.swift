// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

struct SettingsView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    @EnvironmentObject private var updater: AppUpdater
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
                if controllers.pads.isEmpty {
                    Text("No controller connected. Pair one in the Bluetooth settings, or clip your phone into a Backbone or Kishi.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                ForEach(controllers.pads) { pad in
                    HStack(spacing: 12) {
                        Image(systemName: "gamecontroller.fill").foregroundStyle(Theme.accentBright)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(pad.name)
                            HStack(spacing: 4) {
                                ForEach(pad.glyphs, id: \.self) { Image(systemName: $0) }
                            }
                            .font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        if let level = pad.battery {
                            Label("\(Int(level * 100))%", systemImage: batteryIcon(level, charging: pad.charging))
                                .font(.footnote.monospacedDigit())
                                .foregroundStyle(level < 0.15 && !pad.charging ? Theme.warn : .secondary)
                        }
                    }
                }
                NavigationLink("Remap buttons") { RemapView() }
                Toggle("Controller vibration", isOn: $model.prefs.rumbleController)
                Toggle("Phone vibration when playing by touch", isOn: $model.prefs.rumblePhone)
            } header: {
                Text("Controllers")
            } footer: {
                Text("Remapping applies to every physical controller. The game's rumble plays on controllers with motors.")
            }

            Section {
                Picker("Gyro", selection: $model.prefs.gyroMode) {
                    ForEach(GyroMode.allCases) { Text($0.label).tag($0) }
                }
                if model.prefs.gyroMode != .off {
                    LabeledContent("Gyro speed") {
                        Slider(value: $model.prefs.gyroSensitivity, in: 0.3...3).frame(maxWidth: 220)
                    }
                    Toggle("Invert horizontal gyro", isOn: $model.prefs.invertGyroX)
                    Toggle("Invert vertical gyro", isOn: $model.prefs.invertGyroY)
                }
                LabeledContent("Touch look speed") {
                    Slider(value: $model.prefs.lookSensitivity, in: 0.3...3).frame(maxWidth: 220)
                }
            } header: {
                Text("Aiming")
            } footer: {
                Text("Gyro aims by tilting the phone, with touch or a controller. Some touch layouts turn it on for you while aiming.")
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
                Toggle("Announce achievements while playing", isOn: $model.prefs.achievementToasts)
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

            Section {
                if let release = updater.available {
                    UpdateCard(release: release, showDismiss: false)
                        .listRowInsets(EdgeInsets())
                        .listRowBackground(Color.clear)
                }
                Button {
                    updater.check()
                } label: {
                    HStack {
                        Text("Check for updates")
                        Spacer()
                        if updater.checking { ProgressView() }
                    }
                }
                .disabled(updater.checking)
                if let message = updater.message {
                    Text(message).font(.footnote).foregroundStyle(.secondary)
                }
                Toggle("Check automatically", isOn: $updater.automatic)
            } header: {
                Text("Updates")
            } footer: {
                Text("New iPhone and iPad builds are published on GitHub. Updating opens SideStore or AltStore with the new build, or downloads it for your computer tool. Your settings and sign-in are kept.")
            }

            Section("About") {
                LabeledContent("App", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")
                LabeledContent("Engine", value: model.engineVersion)
                Text("Per-game touch layouts come from the Better xCloud community project (MIT licence).")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("Settings")
        .confirmationDialog("Sign out of NexusOS?", isPresented: $confirmSignOut) {
            Button("Sign out", role: .destructive) { model.signOut() }
        }
    }
}

private func batteryIcon(_ level: Float, charging: Bool) -> String {
    if charging { return "battery.100.bolt" }
    switch level {
    case ..<0.15: return "battery.0"
    case ..<0.4: return "battery.25"
    case ..<0.65: return "battery.50"
    case ..<0.9: return "battery.75"
    default: return "battery.100"
    }
}

/// Swap what physical buttons send (e.g. A and B for Nintendo-style controllers).
struct RemapView: View {
    @EnvironmentObject private var model: AppModel

    var body: some View {
        Form {
            Section {
                ForEach(ControllerInput.remappable, id: \.0) { button in
                    Picker(button.1, selection: Binding(
                        get: { model.prefs.remap[button.0] ?? button.0 },
                        set: { model.prefs.remap[button.0] = $0 == button.0 ? nil : $0 })) {
                        ForEach(ControllerInput.remappable, id: \.0) { Text($0.1).tag($0.0) }
                    }
                }
            } footer: {
                Text("Each button on the left sends the button you pick.")
            }
            Section {
                Button("Swap A and B") {
                    model.prefs.remap["gamepadA"] = "gamepadB"
                    model.prefs.remap["gamepadB"] = "gamepadA"
                }
                Button("Reset to default", role: .destructive) { model.prefs.remap = [:] }
                    .disabled(model.prefs.remap.isEmpty)
            }
        }
        .navigationTitle("Remap buttons")
    }
}
