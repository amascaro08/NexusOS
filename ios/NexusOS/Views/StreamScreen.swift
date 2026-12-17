// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import MediaPlayer
import SwiftUI

struct VideoView: UIViewRepresentable {
    let renderer: H264Renderer

    func makeUIView(context: Context) -> VideoHostView {
        let view = VideoHostView()
        view.backgroundColor = .black
        view.renderer = renderer
        return view
    }

    func updateUIView(_ view: VideoHostView, context: Context) {
        // The layer moves between the player, the mini player and an external display;
        // whichever view is on screen takes it back.
        if view.renderer !== renderer || renderer.layer.superlayer !== view.layer { view.renderer = renderer }
    }
}

/// The player. Full screen with the picture kept in aspect in any window shape.
/// On an iPhone Duo half-folded like a laptop, the game plays on the top half and the
/// controls (or, with a controller, the stream info) sit on the bottom half.
struct StreamScreen: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    @EnvironmentObject private var layouts: TouchLayoutStore
    @Environment(\.horizontalSizeClass) private var sizeClass
    let target: StreamTarget

    @State private var fold = FoldInfo()
    @State private var chromeVisible = true
    @State private var hideTask: Task<Void, Never>?
    @State private var confirmEnd = false
    @State private var touchHidden = false
    @State private var showMenu = false
    /// The layout being edited (nil when playing).
    @State private var draft: TouchLayout?
    @State private var selectedControl: String?

    private var layoutKey: String { TouchLayoutStore.key(for: target) }
    private var layout: TouchLayout { draft ?? layouts.active(for: layoutKey, game: target.game) }

    private var showTouch: Bool {
        if draft != nil { return true }
        guard !touchHidden else { return false }
        switch model.prefs.touchControls {
        case .off: return false
        case .always: return true
        case .automatic: return !controllers.hasController && !controllers.mkb.usedThisStream
        }
    }

    var body: some View {
        GeometryReader { geo in
            ZStack {
                Color.black
                if model.prefs.foldSplit, let crease = fold.tabletopCrease(in: geo.size) {
                    VStack(spacing: 0) {
                        player.frame(height: max(0, crease.minY))
                        Color.black.frame(height: crease.height)
                        lowerHalf.frame(maxHeight: .infinity)
                    }
                } else {
                    player
                    if showTouch && (model.connected || draft != nil) {
                        touchPad(dedicated: false)
                    }
                }
                if draft != nil { editorBar } else { chromeLayer }
                ToastView()
            }
            .frame(width: geo.size.width, height: geo.size.height)
            .background(FoldProbe(info: $fold))
        }
        .background(ExternalDisplayAccessory(place: "game").frame(width: 0, height: 0))
        .ignoresSafeArea()
        .statusBarHidden()
        .persistentSystemOverlays(.hidden)
        .defersSystemGestures(on: .all)
        .onAppear {
            if Demo.on && Demo.screen == "menu" { showMenu = true }
            // View + Menu on a controller opens and closes the quick menu.
            let menu = $showMenu
            controllers.onGuide = { menu.wrappedValue.toggle() }
            showChrome()
            controllers.touch.active = showTouch
            preferLandscape(true)
            if let g = target.game { layouts.load(for: g) }
        }
        .onDisappear {
            controllers.onGuide = nil
            PadNavigator.shared.streamOverlay = false
            controllers.touch.active = false
            controllers.touch.reset()
            preferLandscape(false)
            model.reportTouchInput(false)
        }
        .onChange(of: showTouch) { _, on in
            controllers.touch.active = on && draft == nil
            if !on { controllers.touch.reset() }
        }
        .onChange(of: draft == nil) { _, playing in
            controllers.touch.active = playing && showTouch
        }
        .onChange(of: showTouch && !layout.modes.isEmpty, initial: true) { _, on in
            // Games built for touch only send their layout hints while touch is on.
            model.reportTouchInput(on)
        }
        .onChange(of: showMenu || confirmEnd, initial: true) { _, overlay in
            // The controller drives the menu; the game gets nothing meanwhile.
            PadNavigator.shared.streamOverlay = overlay
        }
        .padConfirm("End the stream?", isPresented: $confirmEnd, actionTitle: "End stream") { model.stop() }
        .sheet(isPresented: $showMenu) {
            QuickMenu(target: target, touchHidden: $touchHidden, fold: fold,
                      onEditLayout: { startEditing() }, onEnd: { confirmEnd = true })
                .toggleStyle(PadToggleStyle())
                .padDismissable()
                .environmentObject(model)
                .environmentObject(controllers)
                .environmentObject(layouts)
                .presentationDetents([.medium, .large])
                .presentationBackground(.regularMaterial)
        }
        .background {
            // Esc ends the stream, unless the keyboard plays (then Esc is the game's).
            if model.prefs.mkbMode == .off {
                Button("End stream") { model.stop() }
                    .keyboardShortcut(.escape, modifiers: [])
                    .opacity(0)
            }
        }
    }

    // MARK: Layers

    private var player: some View {
        ZStack {
            if model.externalDisplay {
                VStack(spacing: 10) {
                    Image(systemName: "tv").font(.system(size: 44)).foregroundStyle(Theme.accentBright)
                    Text("Playing on your display").font(.headline)
                    Text(target.title).font(.subheadline).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color(white: 0.05))
            } else if Demo.on {
                // Stands in for the video in demo screenshots.
                Color.clear.overlay { Art(url: target.backdrop, width: 1600) }.clipped()
            } else {
                VideoView(renderer: model.renderer)
            }
            if !model.connected { connecting }
            if model.prefs.showStats && model.connected { statsOverlay.allowsHitTesting(false) }
        }
        .contentShape(Rectangle())
        .onTapGesture { showChrome() }
        .gesture(MagnifyGesture().onEnded { value in
            // Pinch out to fill the screen, in to see the whole picture.
            let fill = value.magnification > 1
            if fill != model.prefs.fillScreen {
                model.prefs.fillScreen = fill
                model.show(Toast(icon: fill ? "arrow.up.left.and.arrow.down.right" : "arrow.down.right.and.arrow.up.left",
                                 title: fill ? "Filling the screen" : "Showing the whole picture"))
            }
        })
    }

    @ViewBuilder private var lowerHalf: some View {
        if showTouch {
            touchPad(dedicated: true)
                .background(Color(white: 0.06))
        } else {
            // With a controller, the bottom half becomes a calm info panel.
            VStack(spacing: 14) {
                Text(target.title).font(.title2.bold())
                if model.connected {
                    statsLine.font(.subheadline.monospacedDigit()).foregroundStyle(.secondary)
                }
                HStack(spacing: 12) {
                    Button { showMenu = true } label: { Label("Menu", systemImage: "line.3.horizontal") }
                        .buttonStyle(.nexus(.secondary, compact: true))
                    Button { touchHidden = false; model.prefs.touchControls = .always } label: {
                        Label("Touch controls", systemImage: "hand.tap")
                    }
                    .buttonStyle(.nexus(.secondary, compact: true))
                    Button(role: .destructive) { confirmEnd = true } label: {
                        Label("End", systemImage: "xmark")
                    }
                    .buttonStyle(.nexus(.destructive, compact: true))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(white: 0.06))
        }
    }

    private func touchPad(dedicated: Bool) -> some View {
        TouchController(state: controllers.touch,
                        layout: layout,
                        opacity: dedicated ? 1 : model.prefs.touchOpacity,
                        scale: model.prefs.touchScale,
                        haptics: model.prefs.hapticFeedback,
                        dedicated: dedicated,
                        editing: draft != nil,
                        selected: selectedControl,
                        hint: model.touchHint,
                        onSelect: { selectedControl = $0 },
                        onEdit: { draft = $0 })
    }

    private var finished: Bool {
        model.lifecycle == "failed" || model.lifecycle == "disconnected"
    }

    /// How far along the connection is, by stage.
    private var progress: Double {
        switch model.lifecycle {
        case "startingSession": 0.1
        case "provisioning": 0.28
        case "waitingForResources": 0.42
        case "readyToConnect": 0.6
        case "connectingWebRTC": 0.8
        case "connected": 1
        default: 0.05
        }
    }

    @ViewBuilder private var connecting: some View {
        ZStack {
            if !target.backdrop.isEmpty {
                Color.clear
                    .overlay { Art(url: target.backdrop, width: 1200) }
                    .clipped()
                    .blur(radius: 24)
                    .overlay(Color.black.opacity(0.6))
            }
            VStack(spacing: 20) {
                if finished {
                    Image(systemName: "wifi.exclamationmark")
                        .font(.largeTitle).foregroundStyle(Theme.warn)
                    Text(model.streamError.isEmpty ? "The stream ended." : model.streamError)
                        .multilineTextAlignment(.center)
                    HStack(spacing: 12) {
                        Button("Close") { model.stop() }
                            .buttonStyle(.nexus(.glass))
                        Button { model.reconnect(target) } label: {
                            Label("Reconnect", systemImage: "arrow.clockwise")
                        }
                        .buttonStyle(.nexus(.primary))
                    }
                    if model.wakeFailed {
                        Button("Connect anyway") { model.connectAnyway(target) }
                            .buttonStyle(.nexus(.glass, compact: true))
                    }
                    ShareLogButton(title: "Share log")
                        .font(.footnote)
                        .tint(.secondary)
                } else {
                    FillingLogo(progress: progress, logo: gameLogo, art: titledArt)
                    VStack(spacing: 6) {
                        Text(target.isCloud || target.game != nil ? target.title : "Connecting to \(target.title)")
                            .font(.title3.bold())
                            .multilineTextAlignment(.center)
                        if model.lifecycle == "waitingForResources", model.queueSeconds > 0 {
                            Label(queueText, systemImage: "hourglass")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(Theme.accentBright)
                        } else if !model.status.isEmpty {
                            Text(model.status).font(.subheadline).foregroundStyle(.secondary)
                                .multilineTextAlignment(.center)
                                .contentTransition(.opacity)
                                .animation(.smooth, value: model.status)
                        }
                        TimelineView(.periodic(from: .now, by: 1)) { context in
                            let seconds = max(0, Int(context.date.timeIntervalSince(model.startedAt)))
                            Text(String(format: "%d:%02d", seconds / 60, seconds % 60))
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.tertiary)
                        }
                    }
                    if !controllers.hasController && model.prefs.touchControls != .off {
                        Label("No controller: \(layout.name.lowercased()) touch controls will appear",
                              systemImage: "hand.tap")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                    HStack(spacing: 12) {
                        Button("Cancel") { model.stop() }
                            .buttonStyle(.nexus(.glass))
                        Button { model.minimized = true } label: {
                            Label("Browse while waiting", systemImage: "pip.enter")
                        }
                        .buttonStyle(.nexus(.glass))
                    }
                }
            }
            .padding(28)
            .frame(maxWidth: 460)
            .padding()
        }
    }

    private var queueText: String {
        let s = model.queueSeconds
        if s < 60 { return "In the queue · under a minute" }
        let m = (s + 30) / 60
        return "In the queue · about \(m) minute\(m == 1 ? "" : "s")"
    }

    /// The game's own logo (Microsoft Store), once fetched.
    private var gameLogo: String {
        if let g = target.game { return model.logos[g.id] ?? "" }
        return ""
    }

    /// Until the logo arrives (or if the store has none): the key art with the title on it.
    private var titledArt: String {
        if let g = target.game { return g.bannerArt }
        return ""
    }

    /// The menu pill and shrink button at the top centre (clear of the shoulder
    /// buttons), and the connection warning under them.
    private var chromeLayer: some View {
        VStack(spacing: 10) {
            if chromeVisible || !model.connected {
                HStack(spacing: 10) {
                    Button { showMenu = true } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "line.3.horizontal")
                            Text(target.title).lineLimit(1)
                            if model.connected && model.stats.rttMs > 0 {
                                Text("\(Int(model.stats.rttMs)) ms")
                                    .font(.caption.monospacedDigit())
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .font(.subheadline.weight(.semibold))
                        .padding(.horizontal, 18)
                        .frame(height: Metrics.tapTarget)
                        .background(.ultraThinMaterial, in: .capsule)
                        .overlay(Capsule().strokeBorder(.white.opacity(0.12)))
                        .contentShape(.capsule)
                    }
                    .buttonStyle(PressableStyle())
                    .accessibilityLabel("Menu")
                    IconButton(systemImage: "pip.enter", label: "Shrink the player") { model.minimized = true }
                }
                .transition(.move(edge: .top).combined(with: .opacity))
                .padding(.top, 10)
            }
            if model.struggling && model.connected {
                strugglingBanner.transition(.move(edge: .top).combined(with: .opacity))
            }
            Spacer()
        }
        .animation(.smooth, value: chromeVisible)
        .animation(.smooth, value: model.struggling)
    }

    private var strugglingBanner: some View {
        HStack(spacing: 12) {
            Image(systemName: "wifi.exclamationmark").font(.title3).foregroundStyle(Theme.warn)
            VStack(alignment: .leading, spacing: 1) {
                Text("Connection is struggling").font(.subheadline.weight(.semibold))
                Text("A lighter picture plays more smoothly.").font(.caption).foregroundStyle(.secondary)
            }
            Button("Lower quality") { model.lowerQuality() }
                .buttonStyle(.nexus(.primary, compact: true))
            IconButton(systemImage: "xmark", label: "Not now") { model.dismissStruggling() }
        }
        .padding(.leading, 16)
        .padding(.trailing, 6)
        .padding(.vertical, 6)
        .background(.ultraThinMaterial, in: .capsule)
        .overlay(Capsule().strokeBorder(Theme.warn.opacity(0.4)))
    }

    // MARK: Layout editor

    private func startEditing() {
        showMenu = false
        selectedControl = nil
        draft = layouts.active(for: layoutKey, game: target.game)
    }

    private var selectedIndex: Int? {
        guard let id = selectedControl else { return nil }
        return draft?.controls.firstIndex { $0.id == id }
    }

    private var editorBar: some View {
        VStack(spacing: 10) {
            HStack(spacing: 10) {
                Button("Cancel") { draft = nil; selectedControl = nil }
                    .buttonStyle(.bordered)
                Menu {
                    Section("Add a button") {
                        ForEach(TouchAction.addable, id: \.0) { action in
                            Button(action.1) { addControl(.button, actions: [action.0]) }
                        }
                    }
                    Button("Stick") { addControl(.stick, actions: []) }
                    Button("D-pad") { addControl(.dpad, actions: []) }
                    Button("Look pad (swipe to aim)") { addControl(.touchpad, actions: []) }
                } label: {
                    Label("Add", systemImage: "plus")
                }
                .buttonStyle(.bordered)
                Menu {
                    ForEach(TouchLayout.builtins) { preset in
                        Button("Start from \(preset.name)") { draft = preset; selectedControl = nil }
                    }
                    if layouts.custom(for: layoutKey) != nil {
                        Button("Delete my layout", role: .destructive) {
                            layouts.deleteCustom(for: layoutKey)
                            draft = nil
                        }
                    }
                } label: {
                    Label("Reset", systemImage: "arrow.counterclockwise")
                }
                .buttonStyle(.bordered)
                Button("Save") {
                    if let draft { layouts.saveCustom(draft, for: layoutKey) }
                    draft = nil
                    selectedControl = nil
                    model.show(Toast(icon: "hand.tap.fill", title: "Layout saved for \(target.title)"))
                }
                .buttonStyle(.borderedProminent)
            }
            .font(.footnote.weight(.semibold))
            .padding(8)
            .background(.ultraThinMaterial, in: .capsule)

            if let i = selectedIndex, let control = draft?.controls[i] {
                HStack(spacing: 14) {
                    Text(controlName(control)).font(.footnote.weight(.semibold)).lineLimit(1)
                    Slider(value: Binding(get: { draft?.controls[i].size ?? 60 },
                                          set: { draft?.controls[i].size = $0 }),
                           in: 32...260)
                        .frame(width: 160)
                    if control.kind == .button {
                        Toggle("Latch", isOn: Binding(get: { draft?.controls[i].toggle ?? false },
                                                      set: { draft?.controls[i].toggle = $0 }))
                            .toggleStyle(.button)
                    }
                    Button(control.hidden ? "Show" : "Hide") { draft?.controls[i].hidden.toggle() }
                    Button(role: .destructive) {
                        draft?.controls.remove(at: i)
                        selectedControl = nil
                    } label: { Image(systemName: "trash") }
                }
                .font(.footnote)
                .padding(.horizontal, 14).padding(.vertical, 8)
                .background(.ultraThinMaterial, in: .capsule)
            } else {
                Text("Drag controls to move them. Tap one to resize or hide it.")
                    .font(.caption)
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .background(.ultraThinMaterial, in: .capsule)
            }
            Spacer()
        }
        .padding(.top, 10)
        .buttonStyle(.bordered)
    }

    private func controlName(_ c: TouchControl) -> String {
        switch c.kind {
        case .stick: c.output == "rightJoystick" ? "Right stick" : "Left stick"
        case .dpad: "D-pad"
        case .touchpad: "Look pad"
        case .button:
            TouchAction.addable.first { $0.0 == c.actions.first }?.1
                ?? (c.layers.isEmpty ? "Button" : "Layer switch")
        }
    }

    private func addControl(_ kind: TouchControl.Kind, actions: [String]) {
        let size: Double = switch kind {
        case .stick: 124
        case .dpad: 110
        case .touchpad: 200
        case .button: 60
        }
        let control = TouchControl(kind: kind, anchor: .bottomCenter, x: 0, y: -170, size: size,
                                   aspect: kind == .touchpad ? 0.8 : 1, actions: actions,
                                   output: kind == .stick || kind == .touchpad ? "rightJoystick" : "")
        draft?.controls.append(control)
        selectedControl = control.id
    }

    private var statsLine: Text {
        Text(String(format: "%.0f fps · %.1f Mbps · %.0f ms · lost %d",
                    model.stats.fps, Double(model.stats.bitrateKbps) / 1000,
                    model.stats.rttMs, model.stats.packetsLost))
    }

    private var statsOverlay: some View {
        VStack {
            HStack {
                statsLine
                    .font(.caption.monospacedDigit())
                    .padding(.horizontal, 10).padding(.vertical, 6)
                    .background(.black.opacity(0.55), in: .capsule)
                Spacer()
            }
            .padding(.top, 54)
            .padding(.horizontal, 24)
            Spacer()
        }
    }

    private func showChrome() {
        chromeVisible = true
        hideTask?.cancel()
        hideTask = Task {
            try? await Task.sleep(for: .seconds(3))
            if !Task.isCancelled { chromeVisible = false }
        }
    }

    /// A regular iPhone plays in landscape. iPad and an unfolded iPhone Duo keep
    /// whatever shape the window has.
    private func preferLandscape(_ on: Bool) {
        guard UIDevice.current.userInterfaceIdiom == .phone, sizeClass != .regular,
              let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else { return }
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: on ? .landscape : .allButUpsideDown)) { _ in }
    }
}

// MARK: - Quick menu

/// Everything you might want mid-game, without ending the stream.
struct QuickMenu: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    @EnvironmentObject private var layouts: TouchLayoutStore
    @Environment(\.dismiss) private var dismiss
    @Environment(\.horizontalSizeClass) private var sizeClass
    let target: StreamTarget
    @Binding var touchHidden: Bool
    let fold: FoldInfo
    var onEditLayout: () -> Void
    var onEnd: () -> Void
    @State private var startedQuality: StreamPrefs.Quality?

    private var key: String { TouchLayoutStore.key(for: target) }
    private var game: Game? { target.game }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack(spacing: 10) {
                        actionButton("Screenshot", "camera.fill") {
                            dismiss()
                            Task { try? await Task.sleep(for: .milliseconds(350)); model.screenshot() }
                        }
                        actionButton("Mini player", "pip.enter") {
                            dismiss()
                            model.minimized = true
                        }
                        if model.pip.isSupported {
                            actionButton("Float", "pip") {
                                dismiss()
                                Task { try? await Task.sleep(for: .milliseconds(350)); model.startPiP() }
                            }
                        }
                        actionButton("End", "xmark.circle.fill", destructive: true) {
                            dismiss()
                            onEnd()
                        }
                    }
                    .padding(.bottom, 6)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
                    if model.connected {
                        LabeledContent("Connection") {
                            Text(String(format: "%.0f fps · %.1f Mbps · %.0f ms",
                                        model.stats.fps, Double(model.stats.bitrateKbps) / 1000, model.stats.rttMs))
                                .monospacedDigit()
                        }
                    }
                    Toggle("Show statistics on screen", isOn: $model.prefs.showStats)
                }

                Section {
                    Picker("Picture", selection: Binding(
                        get: { model.prefs.quality },
                        set: { setQuality($0) })) {
                        ForEach(StreamPrefs.Quality.allCases) { q in
                            VStack(alignment: .leading) {
                                Text(q.label)
                                Text(q.detail).font(.caption).foregroundStyle(.secondary)
                            }
                            .padFocusable(radius: 8) { setQuality(q) }
                            .tag(q)
                        }
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                    Picker("Sharpen", selection: $model.prefs.sharpness) {
                        Text("Off").tag(0.0)
                        Text("Light").tag(0.25)
                        Text("Medium").tag(0.5)
                        Text("Strong").tag(0.75)
                        Text("Maximum").tag(1.0)
                    }
                    .padPicker($model.prefs.sharpness, [0.0, 0.25, 0.5, 0.75, 1.0])
                    Toggle("Fill the screen", isOn: $model.prefs.fillScreen)
                    if let startedQuality, startedQuality != model.prefs.quality {
                        Button(action: restart) {
                            Label("Restart the stream to apply", systemImage: "arrow.clockwise")
                        }
                        .padFocusable(radius: 10, action: restart)
                    }
                } header: {
                    Text("Picture")
                }

                Section("Volume") {
                    SystemVolumeSlider().frame(height: 34)
                }

                touchSection

                Section {
                    Picker("Gyro", selection: $model.prefs.gyroMode) {
                        ForEach(GyroMode.allCases) { Text($0.label).tag($0) }
                    }
                    .padPicker($model.prefs.gyroMode, GyroMode.allCases)
                    if model.prefs.gyroMode != .off {
                        LabeledContent("Gyro speed") {
                            Slider(value: $model.prefs.gyroSensitivity, in: 0.3...3).frame(maxWidth: 200)
                        }
                        .padSlider($model.prefs.gyroSensitivity, in: 0.3...3)
                        if model.prefs.gyroMode == .steer {
                            Button { controllers.recenterGyro() } label: {
                                Label("Recenter steering", systemImage: "scope")
                            }
                            .padFocusable(radius: 10) { controllers.recenterGyro() }
                        } else {
                            Toggle("Invert horizontal gyro", isOn: $model.prefs.invertGyroX)
                            Toggle("Invert vertical gyro", isOn: $model.prefs.invertGyroY)
                        }
                    }
                } header: {
                    Text("Motion")
                } footer: {
                    Text(model.prefs.gyroMode == .steer
                         ? "Hold the phone level and turn it like a wheel. Where you hold it when steering starts is straight ahead."
                         : "Tilt the phone to aim. Works with a controller too.")
                }

                if let game {
                    friendsSection(game)
                    achievementsSection(game)
                }

                if fold.posture != .none {
                    Section("iPhone Duo") {
                        Toggle("Split the screen at the fold", isOn: $model.prefs.foldSplit)
                        Text(fold.summary).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            .navigationTitle(target.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .scrollContentBackground(.hidden)
        }
        .onAppear {
            if startedQuality == nil { startedQuality = model.prefs.quality }
            if let game, !game.xboxTitleId.isEmpty { model.loadAchievements(for: game.xboxTitleId) }
        }
    }

    private func setQuality(_ q: StreamPrefs.Quality) {
        model.prefs.apply(q, wide: UIDevice.current.userInterfaceIdiom == .pad || sizeClass == .regular)
    }

    private func restart() {
        dismiss()
        model.reconnect(target)
    }

    private func actionButton(_ title: String, _ icon: String, destructive: Bool = false,
                              action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 6) {
                Image(systemName: icon).font(.title3)
                Text(title).font(.caption.weight(.semibold))
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 12)
            .foregroundStyle(destructive ? Color.red : Color.primary)
            .background(Theme.card, in: .rect(cornerRadius: 14))
        }
        .padButtonStyle(.plain, radius: 14)
    }

    @ViewBuilder private var touchSection: some View {
        let active = layouts.active(for: key, game: game)
        Section {
            Toggle("Touch controls", isOn: Binding(get: { !touchHidden && model.prefs.touchControls != .off },
                                                   set: { on in
                                                       touchHidden = !on
                                                       if on, model.prefs.touchControls == .off { model.prefs.touchControls = .always }
                                                   }))
            ForEach(layouts.available(for: key, game: game)) { layout in
                Button {
                    choose(layout)
                } label: {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(layout.name).foregroundStyle(.primary)
                            Text(sourceText(layout)).font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        if layout.id == active.id {
                            Image(systemName: "checkmark").foregroundStyle(Theme.accentBright)
                        }
                    }
                }
                .padFocusable(radius: 10) { choose(layout) }
            }
            Button { onEditLayout() } label: {
                Label("Edit layout for this game", systemImage: "square.and.pencil")
            }
            .padFocusable(radius: 10) { onEditLayout() }
            LabeledContent("Opacity") {
                Slider(value: $model.prefs.touchOpacity, in: 0.2...1).frame(maxWidth: 200)
            }
            .padSlider($model.prefs.touchOpacity, in: 0.2...1)
            LabeledContent("Look speed") {
                Slider(value: $model.prefs.lookSensitivity, in: 0.3...3).frame(maxWidth: 200)
            }
            .padSlider($model.prefs.lookSensitivity, in: 0.3...3)
        } header: {
            Text("Touch controls")
        } footer: {
            if game?.touchReady == true && !layouts.available(for: key, game: game).contains(where: { $0.source == .community || $0.source == .official }) {
                Text("Xbox lists this game as touch-ready, but its official layout didn't load this time. Pick a preset or make your own.")
            }
        }
    }

    private func choose(_ layout: TouchLayout) {
        layouts.choose(layout, for: key)
        touchHidden = false
    }

    private func sourceText(_ layout: TouchLayout) -> String {
        switch layout.source {
        case .builtin: "NexusOS preset"
        case .researched: "Made for this game by NexusOS, switches as you play"
        case .custom: "Your layout"
        case .official: "Xbox's own layout for this game, switches as the game asks"
        case .community: layout.author.isEmpty ? "Made for this game (Better xCloud community)"
            : "Made for this game by \(layout.author) (Better xCloud community)"
        }
    }

    @ViewBuilder private func friendsSection(_ game: Game) -> some View {
        let playing = model.friends.filter { $0.online && !game.xboxTitleId.isEmpty && $0.playingTitleId == game.xboxTitleId }
        if !playing.isEmpty {
            Section("Friends playing this") {
                ForEach(playing) { f in
                    HStack(spacing: 10) {
                        Avatar(url: f.picture, size: 30)
                        VStack(alignment: .leading) {
                            Text(f.name)
                            Text(f.presence).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private func achievementsSection(_ game: Game) -> some View {
        let items = model.achievements[game.xboxTitleId] ?? []
        if !items.isEmpty {
            let unlocked = items.filter(\.unlocked).count
            Section("Achievements · \(unlocked) of \(items.count)") {
                ForEach(items.sorted { ($0.unlocked ? 1 : 0, $0.name) < ($1.unlocked ? 1 : 0, $1.name) }.prefix(25)) { a in
                    HStack(spacing: 10) {
                        Image(systemName: a.unlocked ? "trophy.fill" : "trophy")
                            .foregroundStyle(a.unlocked ? Theme.accentBright : .secondary)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(a.secret && !a.unlocked ? "Secret achievement" : a.name)
                            if !(a.secret && !a.unlocked) {
                                Text(a.details).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                            }
                        }
                        Spacer()
                        Text("\(a.gamerscore) G").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
            }
        }
    }
}

/// The system volume slider (apps can't set the volume any other way).
struct SystemVolumeSlider: UIViewRepresentable {
    func makeUIView(context: Context) -> MPVolumeView {
        let view = MPVolumeView(frame: .zero)
        view.tintColor = UIColor(Theme.accentBright)
        return view
    }
    func updateUIView(_ view: MPVolumeView, context: Context) {}
}

/// Toasts (achievements, screenshots, battery) over whatever is on screen.
struct ToastView: View {
    @EnvironmentObject private var model: AppModel

    var body: some View {
        VStack {
            if let toast = model.toast {
                HStack(spacing: 12) {
                    if !toast.image.isEmpty {
                        Art(url: toast.image, width: 80)
                            .frame(width: 40, height: 40)
                            .clipShape(.rect(cornerRadius: 8))
                    } else {
                        Image(systemName: toast.icon)
                            .font(.title3)
                            .foregroundStyle(Theme.accentBright)
                            .frame(width: 40, height: 40)
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(toast.title).font(.subheadline.weight(.semibold))
                        if !toast.detail.isEmpty {
                            Text(toast.detail).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                }
                .padding(.horizontal, 16).padding(.vertical, 10)
                .background(.ultraThickMaterial, in: .capsule)
                .overlay(Capsule().stroke(Theme.accentBright.opacity(0.4)))
                .padding(.top, 14)
                .transition(.move(edge: .top).combined(with: .opacity))
                .onTapGesture { model.toast = nil }
            }
            Spacer()
        }
        .animation(.spring(duration: 0.4), value: model.toast)
    }
}

/// The loading mark: the logo (or the game's poster) sits dim and grey, and fills with
/// colour from the bottom as the connection moves through its stages. Between stages
/// it keeps creeping forward so it never looks stuck.
struct FillingLogo: View {
    let progress: Double
    /// The game's logo (transparent artwork), drawn whole.
    var logo: String = ""
    /// Fallback: wide key art with the title on it.
    var art: String = ""
    @State private var shown = 0.0

    var body: some View {
        ZStack {
            mark
                .grayscale(1)
                .opacity(0.22)
            mark
                .mask(alignment: .bottom) {
                    GeometryReader { geo in
                        Rectangle()
                            .frame(height: geo.size.height * shown)
                            .frame(maxHeight: .infinity, alignment: .bottom)
                    }
                }
                .shadow(color: Theme.accentBright.opacity(0.45 * shown), radius: 24)
        }
        .animation(.easeInOut(duration: 0.4), value: logo)
        .task(id: progress) {
            withAnimation(.easeOut(duration: 0.7)) { shown = max(shown, progress) }
            guard progress < 1 else { return }
            try? await Task.sleep(for: .milliseconds(750))
            guard !Task.isCancelled else { return }
            withAnimation(.linear(duration: 30)) { shown = min(progress + 0.16, 0.97) }
        }
        .accessibilityElement()
        .accessibilityLabel("Connecting")
        .accessibilityValue("\(Int(shown * 100)) percent")
    }

    @ViewBuilder private var mark: some View {
        if !logo.isEmpty {
            Art(url: logo, width: 360, contentMode: .fit)
                .frame(width: 280, height: 150)
        } else if !art.isEmpty {
            Art(url: art, width: 360)
                .frame(width: 300, height: 169)
                .clipShape(.rect(cornerRadius: 16))
        } else {
            Image(systemName: "xbox.logo")
                .resizable()
                .scaledToFit()
                .foregroundStyle(Theme.accentBright)
                .frame(width: 118, height: 118)
        }
    }
}
