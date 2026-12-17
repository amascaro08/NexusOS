// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

/// Settings: a short main page (account, then what you'd change while playing, then
/// the app), each group on its own page.
struct SettingsView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    @EnvironmentObject private var updater: AppUpdater
    /// The page opened with a controller (a NavigationLink can't be opened from code).
    @State private var page: SettingsPage?

    var body: some View {
        Form {
            Section {
                NavigationLink { AccountSettings() } label: { accountRow }
                    .padFocusable(radius: 10, lift: PadLift.none) { page = .account }
                if let release = updater.available {
                    UpdateCard(release: release, showDismiss: false)
                        .listRowInsets(EdgeInsets())
                        .listRowBackground(Color.clear)
                }
            }

            Section("Play") {
                NavigationLink { PictureSettings() } label: {
                    SettingsRow(icon: "sparkles.tv.fill", color: .blue, title: "Picture & connection",
                                value: model.prefs.quality.label)
                }
                .padFocusable(radius: 10, lift: PadLift.none) { page = .picture }
                NavigationLink { ControllerSettings() } label: {
                    SettingsRow(icon: "gamecontroller.fill", color: Theme.accent, title: "Controllers",
                                value: controllers.pads.first?.name ?? "None connected")
                }
                .padFocusable(radius: 10, lift: PadLift.none) { page = .controllers }
                NavigationLink { KeyboardMouseSettings() } label: {
                    SettingsRow(icon: "keyboard.fill", color: .mint, title: "Mouse & keyboard",
                                value: model.prefs.mkbMode.label)
                }
                .padFocusable(radius: 10, lift: PadLift.none) { page = .keyboard }
                NavigationLink { TouchSettings() } label: {
                    SettingsRow(icon: "hand.tap.fill", color: .orange, title: "Touch controls",
                                value: model.prefs.touchControls == .off ? "Off" : "On")
                }
                .padFocusable(radius: 10, lift: PadLift.none) { page = .touch }
                NavigationLink { MotionSettings() } label: {
                    SettingsRow(icon: "gyroscope", color: .purple, title: "Motion & aiming",
                                value: model.prefs.gyroMode.label)
                }
                .padFocusable(radius: 10, lift: PadLift.none) { page = .motion }
            }

            Section {
                Toggle(isOn: $model.prefs.ownedOnly) {
                    SettingsRow(icon: "cloud.fill", color: .cyan, title: "Only games I can play")
                }
                Toggle(isOn: $model.prefs.achievementToasts) {
                    SettingsRow(icon: "trophy.fill", color: .yellow, title: "Achievement pop-ups")
                }
                Toggle(isOn: $model.prefs.hapticFeedback) {
                    SettingsRow(icon: "iphone.radiowaves.left.and.right", color: .pink, title: "Haptic feedback")
                }
                Toggle(isOn: $model.prefs.interfaceSounds) {
                    SettingsRow(icon: "speaker.wave.2.fill", color: .indigo, title: "Interface sounds")
                }
                if model.prefs.interfaceSounds {
                    Toggle(isOn: $model.prefs.startupSound) {
                        SettingsRow(icon: "music.note", color: .teal, title: "Startup sound")
                    }
                }
            } header: {
                Text("App")
            } footer: {
                Text("“Only games I can play” hides cloud games your account can't stream. Haptic feedback also covers the light controller rumble in menus. Interface sounds follow the silent switch and never play during a game.")
            }

            Section {
                NavigationLink { UpdateSettings() } label: {
                    SettingsRow(icon: "arrow.down.circle.fill", color: .green, title: "Updates",
                                value: updater.available != nil ? "Available" : nil)
                }
                .padFocusable(radius: 10, lift: PadLift.none) { page = .updates }
                NavigationLink { AboutSettings() } label: {
                    SettingsRow(icon: "info.circle.fill", color: .gray, title: "About",
                                value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String)
                }
                .padFocusable(radius: 10, lift: PadLift.none) { page = .about }
            }
        }
        .navigationTitle("Settings")
        .navigationDestination(item: $page) { page in
            switch page {
            case .account: AccountSettings()
            case .picture: PictureSettings()
            case .controllers: ControllerSettings()
            case .keyboard: KeyboardMouseSettings()
            case .touch: TouchSettings()
            case .motion: MotionSettings()
            case .updates: UpdateSettings()
            case .about: AboutSettings()
            }
        }
    }

    private var accountRow: some View {
        HStack(spacing: 14) {
            Avatar(url: model.profile.picture, size: 52)
            VStack(alignment: .leading, spacing: 2) {
                Text(model.profile.gamertag.isEmpty ? "Xbox account" : model.profile.gamertag)
                    .font(.title3.weight(.semibold))
                Text("Microsoft account · Xbox").font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 4)
    }
}

enum SettingsPage: Hashable {
    case account, picture, controllers, keyboard, touch, motion, updates, about
}

/// An iOS Settings-style row: a coloured icon tile, a title and an optional value.
struct SettingsRow: View {
    let icon: String
    let color: Color
    let title: String
    var value: String? = nil

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: icon)
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 30, height: 30)
                .background(color.gradient, in: .rect(cornerRadius: 8, style: .continuous))
            Text(title)
            if let value {
                Spacer(minLength: 8)
                Text(value).foregroundStyle(.secondary).lineLimit(1)
            }
        }
    }
}

// MARK: - Pages

struct PictureSettings: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.horizontalSizeClass) private var sizeClass

    private var wide: Bool { UIDevice.current.userInterfaceIdiom == .pad || sizeClass == .regular }

    /// 1440p is offered where it can be seen: iPad and wide windows.
    private var resolutions: [(String, String)] {
        var list = [("p720", "720p"), ("p1080", "1080p")]
        if wide { list.append(("p1440", "1440p")) }
        return list
    }

    var body: some View {
        Form {
            Section {
                Picker("Quality", selection: Binding(get: { model.prefs.quality },
                                                     set: { model.prefs.apply($0, wide: wide) })) {
                    ForEach(StreamPrefs.Quality.allCases) { q in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(q.label)
                            Text(q.detail).font(.caption).foregroundStyle(.secondary)
                        }
                        .padFocusable(radius: 8, lift: PadLift.none) { model.prefs.apply(q, wide: wide) }
                        .tag(q)
                    }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            } header: {
                Text("Quality")
            } footer: {
                Text("Takes effect the next time a game starts. You can also change it from the menu while playing.")
            }

            Section {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text("Sharpen")
                        Spacer()
                        Text(sharpnessLabel).foregroundStyle(.secondary)
                    }
                    Slider(value: $model.prefs.sharpness, in: 0...1, step: 0.25)
                }
                .padSlider($model.prefs.sharpness, in: 0...1, step: 0.25)
                .padding(.vertical, 4)
                Toggle("Fill the screen", isOn: $model.prefs.fillScreen)
                Toggle("Show stream statistics", isOn: $model.prefs.showStats)
            } header: {
                Text("Picture")
            } footer: {
                Text("Sharpening makes streamed games look crisper on this screen, drawn on the GPU as each frame arrives. Filling the screen crops the top and bottom of the picture on tall phones. Pinch the game to switch while playing.")
            }

            Section {
                Picker("Resolution", selection: $model.prefs.resolution) {
                    ForEach(resolutions, id: \.0) { Text($0.1).tag($0.0) }
                }
                .padPicker($model.prefs.resolution, resolutions.map(\.0))
                Picker("Bitrate", selection: $model.prefs.bitrateKbps) {
                    Text("Automatic").tag(0)
                    Text("8 Mbps").tag(8_000)
                    Text("15 Mbps").tag(15_000)
                    Text("25 Mbps").tag(25_000)
                    Text("30 Mbps").tag(30_000)
                    Text("40 Mbps").tag(40_000)
                }
                .padPicker($model.prefs.bitrateKbps, [0, 8_000, 15_000, 25_000, 30_000, 40_000])
                Toggle("High-quality video profile", isOn: $model.prefs.highProfile)
            } header: {
                Text("Advanced")
            } footer: {
                Text("Your console decides what it finally sends. If it refuses the high-quality profile, NexusOS retries with the standard one.")
            }

            Section {
                Toggle("Warn when the connection struggles", isOn: $model.prefs.connectionWarnings)
                Toggle("Get ready when My Xbox is open", isOn: $model.prefs.getReady)
                Toggle("Wake my Xbox when NexusOS opens", isOn: $model.prefs.wakeOnOpen)
                Toggle("Faster loss recovery on home Wi-Fi", isOn: $model.prefs.fastLocalRecovery)
            } header: {
                Text("Connection")
            } footer: {
                Text("Struggling connections get a one-tap switch to a lighter picture for that game; the next one starts at your usual quality. Getting ready connects to your console early so Remote Play starts sooner. Waking your Xbox on open means it's ready by the time you pick a game; it needs the console set to Sleep with remote features on.")
            }

            Section {
                Picker("Smoothness", selection: $model.prefs.smoothness) {
                    Text("Lowest latency").tag("off")
                    Text("Balanced").tag("balanced")
                    Text("Smoothest").tag("smooth")
                }
                .padPicker($model.prefs.smoothness, ["off", "balanced", "smooth"])
                Picker("Frame rate", selection: $model.prefs.frameRate) {
                    Text("60 fps").tag(60)
                    Text("30 fps").tag(30)
                }
                .padPicker($model.prefs.frameRate, [60, 30])
            } header: {
                Text("Motion")
            } footer: {
                Text("Wi-Fi delivers frames unevenly, which shows as jitter. Balanced evens them out with up to one frame of delay. Smoothest holds back up to about a tenth of a second, enough to hide the short pauses some Wi-Fi networks make, at the cost of slower response. Lowest latency shows every frame the moment it arrives. 30 fps asks for half the frames, which halves what the Wi-Fi has to carry; an Xbox at home may still send 60. Frame rate and loss recovery changes apply from the next game.")
            }
        }
        .navigationTitle("Picture & connection")
        .padDismissable()
    }

    private var sharpnessLabel: String {
        switch model.prefs.sharpness {
        case ..<0.01: "Off"
        case ..<0.3: "Light"
        case ..<0.6: "Medium"
        case ..<0.9: "Strong"
        default: "Maximum"
        }
    }
}

struct ControllerSettings: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    @State private var remap = false

    var body: some View {
        Form {
            Section {
                if controllers.pads.isEmpty {
                    Label("Pair an Xbox, DualSense or Switch Pro controller in Bluetooth settings, or clip your phone into a Backbone or Kishi.",
                          systemImage: "gamecontroller")
                        .font(.subheadline).foregroundStyle(.secondary)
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
            } header: {
                Text("Connected")
            }

            Section {
                PercentSlider(title: "Stick dead zone", value: $model.prefs.stickDeadzone, range: 0...0.3)
                PercentSlider(title: "Trigger dead zone", value: $model.prefs.triggerDeadzone, range: 0...0.3)
            } header: {
                Text("Sticks and triggers")
            } footer: {
                Text("Raise the stick dead zone if your character creeps without you touching the stick. The game's own dead zone still applies on top.")
            }

            Section {
                NavigationLink("Remap buttons") { RemapView() }
                    .padFocusable(radius: 10, lift: PadLift.none) { remap = true }
                Toggle("Controller vibration", isOn: $model.prefs.rumbleController)
            } footer: {
                Text("Remapping applies to every physical controller. Rumble plays on controllers with motors.")
            }

            Section {
                LabeledContent("Move", value: "D-pad or left stick")
                LabeledContent("Select · Back", value: "A · B")
                LabeledContent("Switch tabs", value: "LB · RB")
                LabeledContent("Home", value: "Xbox button")
                LabeledContent("Settings", value: "Menu")
                LabeledContent("Favourite · Search", value: "X · Y")
                LabeledContent("Menu while playing", value: "View + Menu")
            } header: {
                Text("Using the app with a controller")
            }
        }
        .navigationTitle("Controllers")
        .navigationDestination(isPresented: $remap) { RemapView() }
        .padDismissable()
    }
}

/// Play with a keyboard and mouse (iPad), and change the keys.
struct KeyboardMouseSettings: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput

    var body: some View {
        let mkb = controllers.mkb
        // Read again on every redraw: binding a key changes the saved key map.
        let map = mkb.describe()
        Form {
            Section {
                LabeledContent("Keyboard", value: mkb.keyboardConnected ? "Connected" : "Not connected")
                LabeledContent("Mouse or trackpad", value: mkb.mouseConnected ? "Connected" : "Not connected")
            } header: {
                Text("Connected")
            } footer: {
                Text("Pair a Bluetooth keyboard and mouse in iPad Settings, or attach a Magic Keyboard.")
            }

            Section {
                Picker("Play with keys", selection: $model.prefs.mkbMode) {
                    ForEach(KeyboardMouseMode.allCases) { Text($0.label).tag($0) }
                }
                .padPicker($model.prefs.mkbMode, KeyboardMouseMode.allCases)
            } footer: {
                Text(model.prefs.mkbMode.detail)
            }

            if model.prefs.mkbMode != .off {
                Section {
                    PercentSlider(title: "Look speed", value: $model.prefs.mouseSensitivity, range: 0.25...4)
                    Toggle("Invert mouse look", isOn: $model.prefs.mouseInvertY)
                } header: {
                    Text("Mouse look")
                } footer: {
                    Text("How fast the mouse turns the camera when it acts as the right stick. Games made for a mouse use their own setting.")
                }

                Section {
                    ForEach(map.actions) { action in
                        Button {
                            mkb.listen(for: action.id)
                        } label: {
                            LabeledContent(action.label, value: keysText(action, listening: mkb.listening))
                        }
                        .foregroundStyle(.primary)
                        .padFocusable(radius: 10, lift: PadLift.none) { mkb.listen(for: action.id) }
                    }
                } header: {
                    Text("Keys")
                } footer: {
                    Text("Tap an action, then press the key or mouse button for it. F1 or the ` key opens the menu while playing.")
                }

                Section {
                    Button("Reset keys to default", role: .destructive) { mkb.resetKeys() }
                        .padFocusable(radius: 10, lift: PadLift.none) { mkb.resetKeys() }
                        .disabled(map.isDefault)
                }
            }

            Section {
                LabeledContent("Move", value: "Arrow keys")
                LabeledContent("Select · Back", value: "Return · Esc")
                LabeledContent("Switch tabs", value: "[ · ] or Page Up · Page Down")
                LabeledContent("Home", value: "F1 or `")
                LabeledContent("Menu while playing", value: "F1 or `")
            } header: {
                Text("Using the app with a keyboard")
            }
        }
        .navigationTitle("Mouse & keyboard")
        .onDisappear { mkb.cancelListening() }
        .padDismissable()
    }

    private func keysText(_ action: KeyAction, listening: String?) -> String {
        if listening == action.id { return "Press a key…" }
        return action.keys.isEmpty ? "Not set" : action.keys.joined(separator: ", ")
    }
}

struct TouchSettings: View {
    @EnvironmentObject private var model: AppModel

    var body: some View {
        Form {
            Section {
                Picker("Show on-screen controls", selection: $model.prefs.touchControls) {
                    ForEach(TouchControlsMode.allCases) { Text($0.label).tag($0) }
                }
                .padPicker($model.prefs.touchControls, TouchControlsMode.allCases)
            } footer: {
                Text("Games with layouts made for them by the community get those; others get a preset you can edit while playing (menu → Edit layout).")
            }
            if model.prefs.touchControls != .off {
                Section("Look") {
                    PercentSlider(title: "Opacity", value: $model.prefs.touchOpacity, range: 0.2...1)
                    PercentSlider(title: "Size", value: $model.prefs.touchScale, range: 0.75...1.3)
                    PercentSlider(title: "Look-pad speed", value: $model.prefs.lookSensitivity, range: 0.3...3)
                    Toggle("Phone vibration", isOn: $model.prefs.rumblePhone)
                }
            }
            Section {
                Toggle("Split the screen at the fold", isOn: $model.prefs.foldSplit)
            } header: {
                Text("iPhone Duo")
            } footer: {
                Text("Half-folded like a laptop, the game plays on the top half and the controls sit on the bottom half.")
            }
        }
        .navigationTitle("Touch controls")
        .padDismissable()
    }
}

struct MotionSettings: View {
    @EnvironmentObject private var model: AppModel

    var body: some View {
        Form {
            Section {
                Picker("Gyro", selection: $model.prefs.gyroMode) {
                    ForEach(GyroMode.allCases) { mode in
                        Text(mode.label)
                            .padFocusable(radius: 8, lift: PadLift.none) { model.prefs.gyroMode = mode }
                            .tag(mode)
                    }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            } footer: {
                Text("Tilt the phone to aim or steer. Works with touch controls and with a controller. Some touch layouts turn aiming on for you.")
            }
            if model.prefs.gyroMode != .off {
                Section("Tuning") {
                    PercentSlider(title: "Gyro speed", value: $model.prefs.gyroSensitivity, range: 0.3...3)
                    Toggle("Invert horizontal", isOn: $model.prefs.invertGyroX)
                    Toggle("Invert vertical", isOn: $model.prefs.invertGyroY)
                }
            }
        }
        .navigationTitle("Motion & aiming")
        .padDismissable()
    }
}

struct AccountSettings: View {
    @EnvironmentObject private var model: AppModel
    @State private var confirmSignOut = false

    var body: some View {
        Form {
            Section {
                VStack(spacing: 10) {
                    Avatar(url: model.profile.picture, size: 88)
                    Text(model.profile.gamertag.isEmpty ? "Xbox account" : model.profile.gamertag)
                        .font(.title2.bold())
                    if !model.profile.displayName.isEmpty, model.profile.displayName != model.profile.gamertag {
                        Text(model.profile.displayName).foregroundStyle(.secondary)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 8)
                .listRowBackground(Color.clear)
            }
            Section {
                LabeledContent("Cloud Gaming", value: model.cloudAvailable ? "Available" : "Needs Game Pass Ultimate")
                LabeledContent("Remote Play", value: model.remotePlayAvailable ? "Available" : "Off on your console")
                LabeledContent("Consoles", value: "\(model.consoles.count)")
            } footer: {
                Text("You signed in on Microsoft's own page; NexusOS never saw your password. Your sign-in is kept in this device's Keychain.")
            }
            Section {
                Button("Sign out", role: .destructive) { confirmSignOut = true }
                    .padFocusable(radius: 10, lift: PadLift.none) { confirmSignOut = true }
            }
        }
        .navigationTitle("Account")
        .padConfirm("Sign out of NexusOS?", isPresented: $confirmSignOut, actionTitle: "Sign out") { model.signOut() }
        .padDismissable()
    }
}

struct UpdateSettings: View {
    @EnvironmentObject private var updater: AppUpdater

    var body: some View {
        Form {
            if let release = updater.available {
                Section {
                    UpdateCard(release: release, showDismiss: false)
                        .listRowInsets(EdgeInsets())
                        .listRowBackground(Color.clear)
                }
            }
            Section {
                Button {
                    updater.check()
                } label: {
                    HStack {
                        Text("Check now")
                        Spacer()
                        if updater.checking { ProgressView() }
                    }
                }
                .padFocusable(radius: 10, lift: PadLift.none) { updater.check() }
                .disabled(updater.checking)
                if let message = updater.message {
                    Text(message).font(.footnote).foregroundStyle(.secondary)
                }
                Toggle("Check automatically", isOn: $updater.automatic)
            } footer: {
                Text("New builds are published on GitHub. Updating opens SideStore or AltStore with the new build (or downloads it for your computer tool). Your settings and sign-in are kept.")
            }
        }
        .navigationTitle("Updates")
        .padDismissable()
    }
}

struct AboutSettings: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.openURL) private var openURL
    private let source = URL(string: "https://github.com/amascaro08/NexusOS")!

    var body: some View {
        Form {
            Section {
                VStack(spacing: 8) {
                    Image("AppLogo")
                        .resizable()
                        .frame(width: 84, height: 84)
                        .clipShape(.rect(cornerRadius: 19, style: .continuous))
                    Text("NexusOS").font(.title2.bold())
                    Text("Xbox Remote Play and Cloud Gaming").foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 8)
                .listRowBackground(Color.clear)
            }
            Section {
                LabeledContent("Version", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")
                LabeledContent("Build", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "")
                LabeledContent("Engine", value: model.engineVersion)
            }
            Section {
                ShareLogButton()
            } footer: {
                Text("A record of what the app did, to help work out connection problems. Sign-in tokens, account and console ids, e-mail and IP addresses are removed before you share it.")
            }
            Section {
                Link("Source code on GitHub", destination: source)
                    .padFocusable(radius: 10, lift: PadLift.none) { openURL(source) }
            } footer: {
                Text("Per-game touch layouts come from the Better xCloud community project (MIT licence). NexusOS is not affiliated with Microsoft or Xbox.")
            }
        }
        .navigationTitle("About")
        .padDismissable()
    }
}

/// A slider with its value as a percentage beside the title.
struct PercentSlider: View {
    let title: String
    @Binding var value: Double
    let range: ClosedRange<Double>

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(title)
                Spacer()
                Text("\(Int((value * 100).rounded()))%").foregroundStyle(.secondary).monospacedDigit()
            }
            Slider(value: $value, in: range)
        }
        .padding(.vertical, 4)
        .padSlider($value, in: range)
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
                    let sends = Binding(
                        get: { model.prefs.remap[button.0] ?? button.0 },
                        set: { model.prefs.remap[button.0] = $0 == button.0 ? nil : $0 })
                    Picker(button.1, selection: sends) {
                        ForEach(ControllerInput.remappable, id: \.0) { Text($0.1).tag($0.0) }
                    }
                    .padPicker(sends, ControllerInput.remappable.map(\.0))
                }
            } footer: {
                Text("Each button on the left sends the button you pick.")
            }
            Section {
                Button("Swap A and B", action: swapAB)
                    .padFocusable(radius: 10, lift: PadLift.none, action: swapAB)
                Button("Reset to default", role: .destructive) { model.prefs.remap = [:] }
                    .padFocusable(radius: 10, lift: PadLift.none) { model.prefs.remap = [:] }
                    .disabled(model.prefs.remap.isEmpty)
            }
        }
        .navigationTitle("Remap buttons")
        .padDismissable()
    }

    private func swapAB() {
        model.prefs.remap["gamepadA"] = "gamepadB"
        model.prefs.remap["gamepadB"] = "gamepadA"
    }
}
