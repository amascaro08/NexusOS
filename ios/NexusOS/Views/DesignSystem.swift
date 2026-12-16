// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

/// Shared sizes so every screen lines up: one corner radius per kind of surface and
/// touch targets that are never smaller than Apple's 44 pt. The corners are tight, as
/// on a console dashboard, rather than iOS's soft round ones.
enum Metrics {
    static let tapTarget: CGFloat = 44
    static let buttonHeight: CGFloat = 48
    static let compactButtonHeight: CGFloat = 40
    static let buttonRadius: CGFloat = 6
    static let compactButtonRadius: CGFloat = 5
    static let cardRadius: CGFloat = 10
    static let tileRadius: CGFloat = 8
    static let posterRadius: CGFloat = 6
    static let gutter: CGFloat = 16
}

/// The app's buttons, console style: flat and square-cornered, a solid green primary, a
/// grey secondary, glass for over art or video, and a red destructive one. Pressing
/// scales them down a touch; with a controller the focused one grows and gets the
/// white ring.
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
            .padFocusable(radius: compact ? Metrics.compactButtonRadius : Metrics.buttonRadius, priority: padPriority) { configuration.trigger() }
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
            .font(compact ? .subheadline.weight(.semibold) : .body.weight(.semibold))
            .lineLimit(1)
            .labelStyle(TightLabelStyle())
            .padding(.horizontal, compact ? 14 : 20)
            .frame(maxWidth: fullWidth ? .infinity : nil)
            .frame(minWidth: compact ? Metrics.compactButtonHeight : Metrics.buttonHeight,
                   minHeight: compact ? Metrics.compactButtonHeight : Metrics.buttonHeight)
            .foregroundStyle(foreground)
            .background(background, in: .rect(cornerRadius: compact ? Metrics.compactButtonRadius : Metrics.buttonRadius, style: .continuous))
            .overlay {
                if kind == .glass {
                    RoundedRectangle(cornerRadius: compact ? Metrics.compactButtonRadius : Metrics.buttonRadius, style: .continuous)
                        .strokeBorder(.white.opacity(0.16))
                }
            }
            .opacity(enabled ? 1 : 0.45)
            .scaleEffect(configuration.isPressed ? 0.96 : 1)
            .brightness(configuration.isPressed ? 0.08 : 0)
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
        case .primary: AnyShapeStyle(Theme.accent)
        case .secondary: AnyShapeStyle(Color(white: 0.24, opacity: 0.92))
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

/// A controller button drawn as on the pad: A, B, X and Y as coloured discs, the
/// shoulder and menu buttons as small dark key caps. (Plain shapes and letters: no
/// console maker's artwork.)
struct ControllerGlyph: View {
    let button: String
    var size: CGFloat = 22

    var body: some View {
        if let color = Self.faceColor(button) {
            Text(button)
                .font(.system(size: size * 0.56, weight: .heavy, design: .rounded))
                .foregroundStyle(Theme.background)
                .frame(width: size, height: size)
                .background(color, in: .circle)
        } else {
            Text(button)
                .font(.system(size: size * 0.46, weight: .bold, design: .rounded))
                .foregroundStyle(.white)
                .padding(.horizontal, size * 0.22)
                .frame(minWidth: size, minHeight: size)
                .background(Theme.tileHigh, in: .rect(cornerRadius: 5, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 5, style: .continuous).strokeBorder(.white.opacity(0.14)))
        }
    }

    /// The same colours as the Linux shell's hints.
    static func faceColor(_ button: String) -> Color? {
        switch button {
        case "A": Color(red: 0x5c / 255, green: 0xc1 / 255, blue: 0x4e / 255)
        case "B": Color(red: 0xe2 / 255, green: 0x4b / 255, blue: 0x3f / 255)
        case "X": Color(red: 0x3b / 255, green: 0x8e / 255, blue: 0xea / 255)
        case "Y": Color(red: 0xf0 / 255, green: 0xc0 / 255, blue: 0x2f / 255)
        default: nil
        }
    }
}

/// What the controller's buttons do here, in the corner while you use a controller
/// (like the hints along the bottom of a console dashboard).
struct PadHintBar: View {
    var signedIn: Bool
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        HStack(spacing: 14) {
            hint("A", "Select")
            hint("B", "Back")
            if signedIn {
                hint("Y", "Search")
                if sizeClass == .regular { hint("LB RB", "Switch") }
            }
        }
        .font(.footnote.weight(.semibold))
        .padding(.horizontal, 14)
        .frame(height: 36)
        .background(.ultraThinMaterial, in: .rect(cornerRadius: 8, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(.white.opacity(0.10)))
        .environment(\.colorScheme, .dark)
        // Above the phone's tab bar; on iPad the sidebar layout leaves the corner free.
        .padding(.trailing, 16)
        .padding(.bottom, sizeClass == .compact ? 76 : 18)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func hint(_ buttons: String, _ label: String) -> some View {
        HStack(spacing: 6) {
            ForEach(buttons.split(separator: " ").map(String.init), id: \.self) { ControllerGlyph(button: $0, size: 20) }
            Text(label).foregroundStyle(.white.opacity(0.85))
        }
    }
}
