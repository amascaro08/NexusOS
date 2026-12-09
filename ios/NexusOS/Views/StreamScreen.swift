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

/// Full-screen stream. The picture keeps its aspect ratio in any window shape: iPhone
/// in either orientation (around the Dynamic Island), iPad, Split View, Stage Manager.
struct StreamScreen: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var controllers: ControllerInput
    let console: Console
    @State private var chromeVisible = true
    @State private var hideTask: Task<Void, Never>?
    @State private var confirmEnd = false

    var body: some View {
        ZStack {
            Color.black
            VideoView(renderer: model.renderer)
            if !model.connected { connecting }
            if model.prefs.showStats && model.connected { statsOverlay }
            if chromeVisible || !model.connected { chrome }
        }
        .ignoresSafeArea()
        .statusBarHidden()
        .persistentSystemOverlays(.hidden)
        .defersSystemGestures(on: .all)
        .contentShape(Rectangle())
        .onTapGesture { showChrome() }
        .onAppear { showChrome() }
        .confirmationDialog("End the stream?", isPresented: $confirmEnd) {
            Button("End stream", role: .destructive) { model.stop() }
        }
        // Hardware keyboards (iPad Magic Keyboard and others).
        .background {
            Button("End stream") { model.stop() }
                .keyboardShortcut(.escape, modifiers: [])
                .opacity(0)
        }
    }

    private var finished: Bool {
        model.lifecycle == "failed" || model.lifecycle == "disconnected"
    }

    @ViewBuilder private var connecting: some View {
        VStack(spacing: 16) {
            if finished {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.largeTitle).foregroundStyle(.orange)
                Text(model.streamError.isEmpty ? "The stream ended." : model.streamError)
                    .multilineTextAlignment(.center)
                Button("Close") { model.stop() }
                    .buttonStyle(.borderedProminent)
            } else {
                ProgressView().controlSize(.large)
                Text("Connecting to \(console.name)…").font(.headline)
                if !model.status.isEmpty {
                    Text(model.status).font(.subheadline).foregroundStyle(.secondary)
                }
                if !controllers.hasController {
                    Label("No controller connected", systemImage: "gamecontroller")
                        .font(.footnote).foregroundStyle(.orange)
                }
            }
        }
        .padding(28)
        .frame(maxWidth: 420)
        .background(.ultraThinMaterial, in: .rect(cornerRadius: 22))
        .padding()
    }

    private var chrome: some View {
        VStack {
            HStack {
                Spacer()
                Button {
                    confirmEnd = true
                } label: {
                    Image(systemName: "xmark")
                        .font(.headline)
                        .frame(width: 44, height: 44)
                        .background(.ultraThinMaterial, in: .circle)
                }
                .accessibilityLabel("End stream")
                .hoverEffect(.highlight)
            }
            Spacer()
        }
        .padding(.top, 20)
        .padding(.horizontal, 24)
    }

    private var statsOverlay: some View {
        VStack {
            HStack {
                Text(String(format: "%.0f fps · %.1f Mbps · %.0f ms · lost %d",
                            model.stats.fps,
                            Double(model.stats.bitrateKbps) / 1000,
                            model.stats.rttMs,
                            model.stats.packetsLost))
                    .font(.caption.monospacedDigit())
                    .padding(.horizontal, 10).padding(.vertical, 6)
                    .background(.black.opacity(0.55), in: .capsule)
                Spacer()
            }
            Spacer()
        }
        .padding(.top, 28)
        .padding(.horizontal, 24)
        .allowsHitTesting(false)
    }

    private func showChrome() {
        chromeVisible = true
        hideTask?.cancel()
        hideTask = Task {
            try? await Task.sleep(for: .seconds(3))
            if !Task.isCancelled { chromeVisible = false }
        }
    }
}
