// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

/// Shared sizes so every screen lines up: one corner radius per kind of surface and
/// touch targets that are never smaller than Apple's 44 pt.
enum Metrics {
    static let tapTarget: CGFloat = 44
    static let buttonHeight: CGFloat = 50
    static let compactButtonHeight: CGFloat = 40
    static let buttonRadius: CGFloat = 14
    static let cardRadius: CGFloat = 22
    static let tileRadius: CGFloat = 16
    static let posterRadius: CGFloat = 12
    static let gutter: CGFloat = 16
}

/// The app's buttons: a green primary, a quiet secondary, glass for over art or
/// video, and a red destructive one. Pressing scales them down a touch. They can be
/// reached with a game controller.
struct NexusButtonStyle: PrimitiveButtonStyle {
    enum Kind { case primary, secondary, glass, destructive }
    var kind: Kind = .primary
    var compact = false
    var fullWidth = false
    /// Picked first when a screen opens with the controller (e.g. Cancel on a pop-up).
    var padPriority = 0

    func makeBody(configuration: Configuration) -> some View {
        // A touch plays the soft select sound; the controller's A plays it (with rumble)
        // in the navigator, so the pad action triggers directly.
        Button(role: configuration.role) {
            Feel.shared.select(rumble: false)
            configuration.trigger()
        } label: {
            configuration.label
        }
            .buttonStyle(NexusButtonLook(kind: kind, compact: compact, fullWidth: fullWidth))
            .padFocusable(radius: compact ? 12 : Metrics.buttonRadius, priority: padPriority) { configuration.trigger() }
    }
}

private struct NexusButtonLook: ButtonStyle {
    let kind: NexusButtonStyle.Kind
    let compact: Bool
    let fullWidth: Bool

    func makeBody(configuration: Configuration) -> some View {
        NexusButtonBody(configuration: configuration, kind: kind, compact: compact, fullWidth: fullWidth)
    }
}

private struct NexusButtonBody: View {
    @Environment(\.isEnabled) private var enabled
    let configuration: ButtonStyleConfiguration
    let kind: NexusButtonStyle.Kind
    let compact: Bool
    let fullWidth: Bool

    var body: some View {
        configuration.label
            .font(compact ? .subheadline.weight(.semibold) : .headline)
            .lineLimit(1)
            .labelStyle(TightLabelStyle())
            .padding(.horizontal, compact ? 14 : 20)
            .frame(maxWidth: fullWidth ? .infinity : nil)
            .frame(minWidth: compact ? Metrics.compactButtonHeight : Metrics.buttonHeight,
                   minHeight: compact ? Metrics.compactButtonHeight : Metrics.buttonHeight)
            .foregroundStyle(foreground)
            .background(background, in: .rect(cornerRadius: compact ? 12 : Metrics.buttonRadius, style: .continuous))
            .overlay {
                if kind == .glass || kind == .secondary {
                    RoundedRectangle(cornerRadius: compact ? 12 : Metrics.buttonRadius, style: .continuous)
                        .strokeBorder(.white.opacity(kind == .glass ? 0.18 : 0.06))
                }
            }
            .opacity(enabled ? 1 : 0.45)
            .scaleEffect(configuration.isPressed ? 0.96 : 1)
            .brightness(configuration.isPressed ? -0.06 : 0)
            .animation(.snappy(duration: 0.18), value: configuration.isPressed)
            .contentShape(.rect)
    }

    private var foreground: Color {
        switch kind {
        case .primary: .white
        case .secondary, .glass: .primary
        case .destructive: Color(red: 1, green: 0.42, blue: 0.4)
        }
    }

    private var background: AnyShapeStyle {
        switch kind {
        case .primary:
            AnyShapeStyle(LinearGradient(colors: [Theme.accentBright, Theme.accent],
                                         startPoint: .top, endPoint: .bottom))
        case .secondary: AnyShapeStyle(Theme.tileHigh)
        case .glass: AnyShapeStyle(.ultraThinMaterial)
        case .destructive: AnyShapeStyle(Color.red.opacity(0.16))
        }
    }
}

/// Icon and title a little closer than the system default.
struct TightLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 8) {
            configuration.icon
            configuration.title
        }
    }
}

extension PrimitiveButtonStyle where Self == NexusButtonStyle {
    static func nexus(_ kind: NexusButtonStyle.Kind, compact: Bool = false, fullWidth: Bool = false) -> NexusButtonStyle {
        NexusButtonStyle(kind: kind, compact: compact, fullWidth: fullWidth)
    }
}

/// A round icon button with a full 44 pt target (toolbars over art, the player, cards).
struct IconButton: View {
    let systemImage: String
    let label: String
    var glass = true
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: systemImage)
                .font(.body.weight(.semibold))
                .frame(width: Metrics.tapTarget, height: Metrics.tapTarget)
                .background(glass ? AnyShapeStyle(.ultraThinMaterial) : AnyShapeStyle(Theme.tile), in: .circle)
                .overlay(Circle().strokeBorder(.white.opacity(0.12)))
                .contentShape(.circle)
        }
        .buttonStyle(PressableStyle(radius: Metrics.tapTarget / 2))
        .accessibilityLabel(label)
    }
}

/// Just the press animation, for custom-drawn buttons and cards (reachable with a
/// game controller; `radius` shapes the focus ring).
struct PressableStyle: PrimitiveButtonStyle {
    var radius: CGFloat = 12

    func makeBody(configuration: Configuration) -> some View {
        Button(configuration)
            .buttonStyle(PressableLook())
            .padFocusable(radius: radius) { configuration.trigger() }
    }
}

private struct PressableLook: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .brightness(configuration.isPressed ? -0.04 : 0)
            .animation(.snappy(duration: 0.18), value: configuration.isPressed)
    }
}

/// A big two-line play button: what happens and where it plays.
struct PlayOptionButton: View {
    let title: String
    let detail: String
    let systemImage: String
    var prominent = true
    var busy = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                ZStack {
                    if busy {
                        ProgressView().tint(prominent ? .white : nil)
                    } else {
                        Image(systemName: systemImage).font(.title3.weight(.semibold))
                    }
                }
                .frame(width: 28)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.headline).lineLimit(1)
                    Text(detail).font(.caption.weight(.medium)).opacity(0.8).lineLimit(1)
                }
                Spacer(minLength: 0)
                Image(systemName: "play.fill").font(.subheadline).opacity(0.7)
            }
            .padding(.horizontal, 18)
            .frame(maxWidth: .infinity, minHeight: 60)
        }
        .buttonStyle(NexusButtonStyle(kind: prominent ? .primary : .secondary))
    }
}

/// Section heading used above shelves and groups.
struct SectionHeader: View {
    let title: String
    var subtitle: String? = nil
    var trailing: (String, () -> Void)? = nil

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.title3.weight(.bold))
                if let subtitle {
                    Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
                }
            }
            Spacer()
            if let trailing {
                Button(trailing.0, action: trailing.1)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.accentBright)
                    .frame(minHeight: Metrics.tapTarget)
                    .padFocusable(radius: 8, action: trailing.1)
            }
        }
    }
}

/// The standard raised surface.
struct CardBackground: ViewModifier {
    var radius = Metrics.cardRadius
    func body(content: Content) -> some View {
        content
            .background(Theme.card, in: .rect(cornerRadius: radius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(Theme.cardBorder))
    }
}

extension View {
    func card(radius: CGFloat = Metrics.cardRadius) -> some View { modifier(CardBackground(radius: radius)) }
}

/// Exports the engine log with private details removed and opens the share sheet.
struct ShareLogButton: View {
    @EnvironmentObject private var model: AppModel
    var title = "Share connection log"
    var style: NexusButtonStyle.Kind? = nil
    @State private var requested = false
    @State private var item: SharedFile?

    var body: some View {
        Group {
            if let style {
                Button(action: request) { Label(title, systemImage: "doc.text") }
                    .buttonStyle(.nexus(style))
            } else {
                Button(action: request) { Label(title, systemImage: "doc.text") }
                    .padFocusable(radius: 8, action: request)
            }
        }
        .onChange(of: model.exportedLog) { _, url in
            guard requested, let url else { return }
            requested = false
            item = SharedFile(url: url)
        }
        .sheet(item: $item) { file in
            ActivitySheet(items: [file.url]).ignoresSafeArea().padDismissable()
        }
    }

    private func request() {
        requested = true
        model.exportLog()
    }
}

struct SharedFile: Identifiable {
    let url: URL
    var id: String { url.path }
}

struct ActivitySheet: UIViewControllerRepresentable {
    let items: [Any]
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}
