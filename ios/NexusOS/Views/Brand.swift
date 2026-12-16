// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

// The NexusOS mark: a green ring around an N, drawn in code so it can animate. The
// geometry is traced from the app icon (AppLogo.png), measured in a square whose side
// is the ring's outer diameter, so the launch image, the splash and the icon line up.

/// The ring's centre line (stroke it with `NexusMark.ringWidth`).
struct NexusRingShape: Shape {
    func path(in rect: CGRect) -> Path {
        let r = NexusMark.ringRadius * min(rect.width, rect.height)
        return Path(ellipseIn: CGRect(x: rect.midX - r, y: rect.midY - r, width: r * 2, height: r * 2))
    }
}

/// The N inside the ring.
struct NexusNShape: Shape {
    func path(in rect: CGRect) -> Path {
        let s = min(rect.width, rect.height)
        let ox = rect.midX - s / 2, oy = rect.midY - s / 2
        var path = Path()
        let points = NexusMark.nPoints.map { CGPoint(x: ox + $0.x * s, y: oy + $0.y * s) }
        path.addLines(points)
        path.closeSubpath()
        return path
    }
}

enum NexusMark {
    static let ringRadius: CGFloat = 0.4546
    static let ringWidth: CGFloat = 0.0908
    static let innerRadius: CGFloat = 0.4092
    /// Clockwise from the top-left corner of the left bar.
    static let nPoints: [CGPoint] = [
        CGPoint(x: 0.2085, y: 0.2177), CGPoint(x: 0.3598, y: 0.2177),
        CGPoint(x: 0.6762, y: 0.6331), CGPoint(x: 0.6762, y: 0.2177),
        CGPoint(x: 0.7923, y: 0.2177), CGPoint(x: 0.7923, y: 0.7831),
        CGPoint(x: 0.6417, y: 0.7831), CGPoint(x: 0.3246, y: 0.3663),
        CGPoint(x: 0.3246, y: 0.7831), CGPoint(x: 0.2085, y: 0.7831),
    ]
    static let letter = Color(red: 0xea / 255, green: 0xf5 / 255, blue: 0xea / 255)
    static let innerGlow = Color(red: 0x12 / 255, green: 0x4a / 255, blue: 0x12 / 255)
    /// Point size of the logo in the launch image (LaunchLogo): the splash starts at
    /// exactly this size so the hand-off from the system launch screen is invisible.
    static let launchSize: CGFloat = 150
}

/// The still logo: ring, N and the soft green glow inside the ring.
struct NexusLogo: View {
    var size: CGFloat = 64
    /// The glow around the ring (0 for none).
    var halo: Double = 0.45

    var body: some View {
        ZStack {
            Circle()
                .fill(RadialGradient(colors: [NexusMark.innerGlow, NexusMark.innerGlow.opacity(0)],
                                     center: .center, startRadius: 0, endRadius: size * NexusMark.innerRadius))
                .frame(width: size * NexusMark.innerRadius * 2, height: size * NexusMark.innerRadius * 2)
            if halo > 0 {
                NexusRingShape()
                    .stroke(Theme.accentBright, lineWidth: size * NexusMark.ringWidth)
                    .blur(radius: size * 0.06)
                    .opacity(halo)
            }
            NexusRingShape()
                .stroke(Theme.accentBright, lineWidth: size * NexusMark.ringWidth)
            NexusNShape().fill(NexusMark.letter)
        }
        .frame(width: size, height: size)
        .accessibilityElement()
        .accessibilityLabel("NexusOS")
    }
}

/// The opening screen: the logo from the launch screen comes alive (a light runs
/// round the ring, the glow swells, a shine crosses the N, the name appears) and keeps
/// moving while your saved sign-in is restored, then opens into the app.
struct SplashView: View {
    /// Set when the app is ready: the logo grows and fades into the first screen.
    var leaving: Bool
    /// Shown under the name when restoring takes a while.
    var detail: String?
    @State private var start = Date()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private let size = NexusMark.launchSize

    var body: some View {
        TimelineView(.animation(paused: leaving && reduceMotion)) { context in
            let t = max(0, context.date.timeIntervalSince(start))
            ZStack {
                Theme.background
                logo(t)
                    .scaleEffect(leaving && !reduceMotion ? 1.22 : 1)
                    .overlay(alignment: .top) {
                        wordmark(t)
                            .fixedSize()
                            .offset(y: size + 26)
                    }
                    .opacity(leaving ? 0 : 1)
                    .animation(.easeIn(duration: 0.4), value: leaving)
            }
        }
        .ignoresSafeArea()
        .onAppear { start = Date() }
    }

    private func logo(_ t: Double) -> some View {
        let motion = reduceMotion ? 0 : 1.0
        // The light: fades in, races once round, then keeps a calm orbit.
        let arcIn = smooth((t - 0.05) / 0.25)
        let spin = t < 0.9 ? ease(t / 0.9) * 540 : 540 + (t - 0.9) * 220
        // The glow swells as the light completes its first lap, then breathes.
        let swell = smooth((t - 0.2) / 0.5) * (1 - 0.6 * smooth((t - 0.9) / 0.6))
        let breathe = t > 1.2 ? 0.5 + 0.5 * sin((t - 1.2) * 2.4) : 0
        // A shine crosses the N after the first lap, then every 2.6 s.
        let shineCycle = (t - 0.55).truncatingRemainder(dividingBy: 2.6)
        let shine = t < 0.55 ? -1 : shineCycle / 0.7

        return ZStack {
            Circle()
                .fill(Theme.accentBright)
                .frame(width: size * 1.15, height: size * 1.15)
                .blur(radius: size * 0.28)
                .opacity((0.10 + 0.22 * swell + 0.08 * breathe) * motion)
            NexusLogo(size: size)
            if motion > 0 {
                // The running light, with a blurred copy for its glow.
                arc
                    .blur(radius: size * 0.05)
                    .opacity(0.9 * arcIn)
                    .rotationEffect(.degrees(spin - 90))
                arc
                    .opacity(arcIn)
                    .rotationEffect(.degrees(spin - 90))
                if shine >= 0 && shine <= 1 {
                    ZStack {
                        LinearGradient(stops: [.init(color: .clear, location: 0),
                                               .init(color: .white.opacity(0.85), location: 0.5),
                                               .init(color: .clear, location: 1)],
                                       startPoint: .leading, endPoint: .trailing)
                            .frame(width: size * 0.28, height: size * 1.2)
                            .rotationEffect(.degrees(24))
                            .offset(x: size * (-0.55 + 1.1 * shine))
                    }
                    .frame(width: size, height: size)
                    .mask(NexusNShape())
                    .blendMode(.plusLighter)
                }
            }
        }
        .frame(width: size, height: size)
    }

    /// A bright comet on the ring: white head, green tail.
    private var arc: some View {
        NexusRingShape()
            .trim(from: 0, to: 0.30)
            .stroke(AngularGradient(stops: [.init(color: Theme.accentBright.opacity(0), location: 0),
                                            .init(color: Theme.accentBright, location: 0.18),
                                            .init(color: .white, location: 0.30),
                                            .init(color: .white.opacity(0), location: 0.31)],
                                    center: .center),
                    style: StrokeStyle(lineWidth: size * NexusMark.ringWidth * 1.05, lineCap: .round))
            .frame(width: size, height: size)
            .blendMode(.plusLighter)
    }

    private func wordmark(_ t: Double) -> some View {
        let shown = reduceMotion ? 1 : smooth((t - 0.35) / 0.5)
        return VStack(spacing: 10) {
            Text("NexusOS")
                .font(.system(size: 30, weight: .semibold))
                .tracking(2 + 8 * (1 - shown))
                .foregroundStyle(.white)
            Text(detail ?? " ")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .opacity(detail == nil ? 0 : 1)
                .animation(.easeOut(duration: 0.3), value: detail)
        }
        .opacity(shown)
        .offset(y: 10 * (1 - shown))
    }

    private func smooth(_ x: Double) -> Double {
        let c = min(max(x, 0), 1)
        return c * c * (3 - 2 * c)
    }

    private func ease(_ x: Double) -> Double {
        let c = min(max(x, 0), 1)
        return 1 - pow(1 - c, 3)
    }
}
