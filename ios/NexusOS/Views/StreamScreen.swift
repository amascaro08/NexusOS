// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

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
        if view.renderer !== renderer { view.renderer = renderer }
    }
}

/// The player. Full screen with the picture kept in aspect in any window shape.
/// On an iPhone Duo half-folded like a laptop, the game plays on the top half and the
/// controls (or, with a controller, the stream info) sit on the bottom half.
struct StreamScreen: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    @Environment(\.horizontalSizeClass) private var sizeClass
    let target: StreamTarget

    @State private var fold = FoldInfo()
    @State private var chromeVisible = true
    @State private var hideTask: Task<Void, Never>?
    @State private var confirmEnd = false
    @State private var touchHidden = false

    private var showTouch: Bool {
        guard !touchHidden else { return false }
        switch model.prefs.touchControls {
        case .off: return false
        case .always: return true
        case .automatic: return !controllers.hasController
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
                    if showTouch && model.connected {
                        touchPad(dedicated: false)
                    }
                }
                chromeLayer
            }
            .frame(width: geo.size.width, height: geo.size.height)
            .background(FoldProbe(info: $fold))
        }
        .ignoresSafeArea()
        .statusBarHidden()
        .persistentSystemOverlays(.hidden)
        .defersSystemGestures(on: .all)
        .onAppear {
            showChrome()
            controllers.touch.active = showTouch
            preferLandscape(true)
        }
        .onDisappear { preferLandscape(false) }
        .onChange(of: showTouch) { _, on in
            controllers.touch.active = on
            if !on { controllers.touch.reset() }
        }
        .confirmationDialog("End the stream?", isPresented: $confirmEnd) {
            Button("End stream", role: .destructive) { model.stop() }
        }
        .background {
            Button("End stream") { model.stop() }
                .keyboardShortcut(.escape, modifiers: [])
                .opacity(0)
        }
    }

    // MARK: Layers

    private var player: some View {
        ZStack {
            VideoView(renderer: model.renderer)
            if !model.connected { connecting }
            if model.prefs.showStats && model.connected { statsOverlay.allowsHitTesting(false) }
        }
        .contentShape(Rectangle())
        .onTapGesture { showChrome() }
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
                    Button { touchHidden = false; model.prefs.touchControls = .always } label: {
                        Label("Touch controls", systemImage: "hand.tap")
                    }
                    .buttonStyle(.bordered)
                    Button(role: .destructive) { confirmEnd = true } label: {
                        Label("End", systemImage: "xmark")
                    }
                    .buttonStyle(.bordered)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(white: 0.06))
        }
    }

    private func touchPad(dedicated: Bool) -> some View {
        TouchController(state: controllers.touch,
                        opacity: dedicated ? 1 : model.prefs.touchOpacity,
                        scale: model.prefs.touchScale,
                        haptics: model.prefs.hapticFeedback,
                        dedicated: dedicated)
            .padding(dedicated ? 0 : 0)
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
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.largeTitle).foregroundStyle(Theme.warn)
                    Text(model.streamError.isEmpty ? "The stream ended." : model.streamError)
                        .multilineTextAlignment(.center)
                    Button("Close") { model.stop() }
                        .buttonStyle(.borderedProminent)
                } else {
                    FillingLogo(progress: progress, logo: gameLogo, art: titledArt)
                    VStack(spacing: 6) {
                        Text(target.isCloud ? target.title : "Connecting to \(target.title)")
                            .font(.title3.bold())
                            .multilineTextAlignment(.center)
                        if !model.status.isEmpty {
                            Text(model.status).font(.subheadline).foregroundStyle(.secondary)
                                .multilineTextAlignment(.center)
                                .contentTransition(.opacity)
                                .animation(.smooth, value: model.status)
                        }
                    }
                    if !controllers.hasController && model.prefs.touchControls != .off {
                        Label("No controller: on-screen controls will appear", systemImage: "hand.tap")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                    Button("Cancel") { model.stop() }
                        .buttonStyle(.bordered)
                }
            }
            .padding(28)
            .frame(maxWidth: 440)
            .padding()
        }
    }

    /// The game's own logo (Microsoft Store), once fetched.
    private var gameLogo: String {
        if case .game(let g) = target { return model.logos[g.id] ?? "" }
        return ""
    }

    /// Until the logo arrives (or if the store has none): the key art with the title on it.
    private var titledArt: String {
        if case .game(let g) = target { return g.bannerArt }
        return ""
    }

    /// A small menu button at the top centre (clear of the shoulder buttons).
    private var chromeLayer: some View {
        VStack {
            if chromeVisible || !model.connected {
                Menu {
                    Button { model.prefs.showStats.toggle() } label: {
                        Label(model.prefs.showStats ? "Hide statistics" : "Show statistics", systemImage: "chart.bar")
                    }
                    if model.prefs.touchControls != .off {
                        Button { touchHidden.toggle() } label: {
                            Label(touchHidden ? "Show touch controls" : "Hide touch controls", systemImage: "hand.tap")
                        }
                    }
                    if fold.posture == .partiallyOpen {
                        Button { model.prefs.foldSplit.toggle() } label: {
                            Label(model.prefs.foldSplit ? "Use the whole screen" : "Split at the fold", systemImage: "rectangle.split.1x2")
                        }
                    }
                    if fold.posture != .none {
                        Text(fold.summary)
                    }
                    Divider()
                    Button(role: .destructive) { confirmEnd = true } label: {
                        Label("End stream", systemImage: "xmark.circle")
                    }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "chevron.down")
                        Text(target.title).lineLimit(1)
                    }
                    .font(.footnote.weight(.semibold))
                    .padding(.horizontal, 14).padding(.vertical, 8)
                    .background(.ultraThinMaterial, in: .capsule)
                }
                .transition(.move(edge: .top).combined(with: .opacity))
                .padding(.top, 10)
            }
            Spacer()
        }
        .animation(.smooth, value: chromeVisible)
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
