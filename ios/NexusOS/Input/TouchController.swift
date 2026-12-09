// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import simd
import SwiftUI
import UIKit

/// An on-screen Xbox controller. Every control tracks its own finger, so sticks,
/// buttons and triggers can be held together. It lays itself out for the space it is
/// given: the whole screen (overlay) or the lower half of a half-folded iPhone Duo.
struct TouchController: View {
    let state: TouchPadState
    var opacity: Double = 0.55
    var scale: Double = 1.0
    var haptics = true
    /// Lower-half layout: everything is reachable and nothing covers the picture.
    var dedicated = false

    var body: some View {
        GeometryReader { geo in
            let s = unit(geo.size)
            ZStack {
                // Shoulders and triggers
                VStack {
                    HStack(alignment: .top) {
                        VStack(spacing: 8 * s) {
                            TriggerControl(label: "LT", s: s, haptics: haptics) { state.leftTrigger = $0 }
                            PadButton(label: "LB", shape: .bumper, s: s, haptics: haptics) { press(.leftShoulder, $0) }
                        }
                        Spacer()
                        VStack(spacing: 8 * s) {
                            TriggerControl(label: "RT", s: s, haptics: haptics) { state.rightTrigger = $0 }
                            PadButton(label: "RB", shape: .bumper, s: s, haptics: haptics) { press(.rightShoulder, $0) }
                        }
                    }
                    Spacer()
                }
                .padding(.horizontal, 18 * s)
                .padding(.top, dedicated ? 10 * s : 18 * s)

                // Sticks, D-pad and face buttons
                VStack {
                    Spacer()
                    HStack(alignment: .bottom) {
                        VStack(alignment: .leading, spacing: 14 * s) {
                            Joystick(s: s, haptics: haptics,
                                     onMove: { state.left = $0 },
                                     onClick: { press(.leftThumb, $0) })
                            DPad(s: s, haptics: haptics) { button, down in press(button, down) }
                                .padding(.leading, 70 * s)
                        }
                        Spacer()
                        VStack(alignment: .trailing, spacing: 14 * s) {
                            FaceButtons(s: s, haptics: haptics) { button, down in press(button, down) }
                            Joystick(s: s, haptics: haptics,
                                     onMove: { state.right = $0 },
                                     onClick: { press(.rightThumb, $0) })
                                .padding(.trailing, 80 * s)
                        }
                    }
                }
                .padding(.horizontal, 22 * s)
                .padding(.bottom, 16 * s)

                // View, Xbox and Menu sit between the sticks, as on the controller.
                VStack {
                    Spacer()
                    centreButtons(s)
                }
                .padding(.bottom, dedicated ? 24 * s : 34 * s)
            }
            .opacity(opacity)
        }
        .onDisappear { state.reset() }
    }

    private func centreButtons(_ s: CGFloat) -> some View {
        HStack(spacing: 22 * s) {
            PadButton(systemImage: "rectangle.on.rectangle", shape: .small, s: s, haptics: haptics) { press(.view, $0) }
            PadButton(systemImage: "xbox.logo", shape: .small, s: s, haptics: haptics) { press(.nexus, $0) }
            PadButton(systemImage: "line.3.horizontal", shape: .small, s: s, haptics: haptics) { press(.menu, $0) }
        }
    }

    /// One point of design scale: controls grow on larger screens, shrink on small.
    private func unit(_ size: CGSize) -> CGFloat {
        let base = min(size.width / 760, size.height / 360)
        return CGFloat(scale) * min(max(base, 0.72), 1.35)
    }

    private func press(_ button: PadButtons, _ down: Bool) {
        if down { state.buttons.insert(button) } else { state.buttons.remove(button) }
    }
}

// MARK: - Controls

private func buzz(_ on: Bool, _ style: UIImpactFeedbackGenerator.FeedbackStyle = .light) {
    if on { UIImpactFeedbackGenerator(style: style).impactOccurred() }
}

/// A finger-down / finger-up gesture that doesn't wait for movement.
private struct Hold: ViewModifier {
    let changed: (Bool) -> Void
    @GestureState private var down = false

    func body(content: Content) -> some View {
        content
            .gesture(
                DragGesture(minimumDistance: 0)
                    .updating($down) { _, state, _ in state = true }
            )
            .onChange(of: down) { _, now in changed(now) }
    }
}

private struct PadButton: View {
    enum Shape { case face, bumper, small }
    var label: String? = nil
    var systemImage: String? = nil
    var tint: Color = .white
    let shape: Shape
    let s: CGFloat
    let haptics: Bool
    let changed: (Bool) -> Void
    @State private var pressed = false

    init(label: String? = nil, systemImage: String? = nil, tint: Color = .white, shape: Shape,
         s: CGFloat, haptics: Bool, changed: @escaping (Bool) -> Void) {
        self.label = label
        self.systemImage = systemImage
        self.tint = tint
        self.shape = shape
        self.s = s
        self.haptics = haptics
        self.changed = changed
    }

    var body: some View {
        let size: CGSize = switch shape {
        case .face: CGSize(width: 58 * s, height: 58 * s)
        case .bumper: CGSize(width: 92 * s, height: 38 * s)
        case .small: CGSize(width: 40 * s, height: 40 * s)
        }
        ZStack {
            if shape == .bumper {
                RoundedRectangle(cornerRadius: 12 * s).fill(.white.opacity(pressed ? 0.45 : 0.16))
                RoundedRectangle(cornerRadius: 12 * s).stroke(.white.opacity(0.45), lineWidth: 1.5)
            } else {
                Circle().fill(pressed ? tint.opacity(0.7) : .black.opacity(0.35))
                Circle().stroke(tint.opacity(0.85), lineWidth: shape == .face ? 2.5 : 1.5)
            }
            if let label {
                Text(label).font(.system(size: (shape == .face ? 24 : 15) * s, weight: .bold, design: .rounded))
                    .foregroundStyle(pressed && shape == .face ? .black : tint)
            }
            if let systemImage {
                Image(systemName: systemImage).font(.system(size: 15 * s, weight: .semibold)).foregroundStyle(.white)
            }
        }
        .frame(width: size.width, height: size.height)
        .scaleEffect(pressed ? 0.92 : 1)
        .contentShape(Rectangle().inset(by: -8 * s))
        .modifier(Hold { down in
            pressed = down
            if down { buzz(haptics) }
            changed(down)
        })
        .accessibilityLabel(label ?? systemImage ?? "Button")
    }
}

private struct TriggerControl: View {
    let label: String
    let s: CGFloat
    let haptics: Bool
    let changed: (Float) -> Void
    @State private var pressed = false

    var body: some View {
        Text(label)
            .font(.system(size: 15 * s, weight: .bold, design: .rounded))
            .foregroundStyle(.white)
            .frame(width: 92 * s, height: 44 * s)
            .background(UnevenRoundedRectangle(topLeadingRadius: 18 * s, bottomLeadingRadius: 8 * s,
                                               bottomTrailingRadius: 8 * s, topTrailingRadius: 18 * s)
                .fill(.white.opacity(pressed ? 0.45 : 0.16)))
            .overlay(UnevenRoundedRectangle(topLeadingRadius: 18 * s, bottomLeadingRadius: 8 * s,
                                            bottomTrailingRadius: 8 * s, topTrailingRadius: 18 * s)
                .stroke(.white.opacity(0.45), lineWidth: 1.5))
            .scaleEffect(pressed ? 0.94 : 1)
            .contentShape(Rectangle().inset(by: -8 * s))
            .modifier(Hold { down in
                pressed = down
                if down { buzz(haptics, .medium) }
                changed(down ? 1 : 0)
            })
    }
}

private struct FaceButtons: View {
    let s: CGFloat
    let haptics: Bool
    let changed: (PadButtons, Bool) -> Void

    var body: some View {
        let gap = 62 * s
        ZStack {
            PadButton(label: "Y", tint: Color(red: 1, green: 0.78, blue: 0.2), shape: .face, s: s, haptics: haptics) { changed(.y, $0) }
                .offset(y: -gap)
            PadButton(label: "X", tint: Color(red: 0.25, green: 0.55, blue: 1), shape: .face, s: s, haptics: haptics) { changed(.x, $0) }
                .offset(x: -gap)
            PadButton(label: "B", tint: Color(red: 1, green: 0.3, blue: 0.3), shape: .face, s: s, haptics: haptics) { changed(.b, $0) }
                .offset(x: gap)
            PadButton(label: "A", tint: Color(red: 0.3, green: 0.85, blue: 0.35), shape: .face, s: s, haptics: haptics) { changed(.a, $0) }
                .offset(y: gap)
        }
        .frame(width: gap * 2 + 60 * s, height: gap * 2 + 60 * s)
    }
}

/// D-pad: one finger rolls between directions (and diagonals) without lifting.
private struct DPad: View {
    let s: CGFloat
    let haptics: Bool
    let changed: (PadButtons, Bool) -> Void
    @State private var held: PadButtons = []

    var body: some View {
        let size = 120 * s
        ZStack {
            Image(systemName: "dpad")
                .resizable()
                .scaledToFit()
                .foregroundStyle(.white.opacity(0.55))
            if !held.isEmpty {
                Image(systemName: fillName)
                    .resizable()
                    .scaledToFit()
                    .foregroundStyle(.white)
            }
        }
        .frame(width: size, height: size)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { value in update(direction(value.location, size: size)) }
                .onEnded { _ in update([]) }
        )
    }

    private var fillName: String {
        if held.contains(.dpadUp) { return "dpad.up.filled" }
        if held.contains(.dpadDown) { return "dpad.down.filled" }
        if held.contains(.dpadLeft) { return "dpad.left.filled" }
        return "dpad.right.filled"
    }

    private func direction(_ p: CGPoint, size: CGFloat) -> PadButtons {
        let v = CGVector(dx: p.x - size / 2, dy: p.y - size / 2)
        guard hypot(v.dx, v.dy) > size * 0.12 else { return [] }
        let angle = atan2(-v.dy, v.dx) * 180 / .pi  // 0 = right, 90 = up
        var out: PadButtons = []
        if angle > 22.5 && angle < 157.5 { out.insert(.dpadUp) }
        if angle < -22.5 && angle > -157.5 { out.insert(.dpadDown) }
        if abs(angle) < 67.5 { out.insert(.dpadRight) }
        if abs(angle) > 112.5 { out.insert(.dpadLeft) }
        return out
    }

    private func update(_ now: PadButtons) {
        guard now != held else { return }
        let added = now.subtracting(held)
        for b in [PadButtons.dpadUp, .dpadDown, .dpadLeft, .dpadRight] {
            if held.contains(b) && !now.contains(b) { changed(b, false) }
            if now.contains(b) && !held.contains(b) { changed(b, true) }
        }
        if !added.isEmpty { buzz(haptics) }
        held = now
    }
}

/// An analogue stick. A quick tap without moving clicks it (L3 / R3).
private struct Joystick: View {
    let s: CGFloat
    let haptics: Bool
    let onMove: (SIMD2<Float>) -> Void
    let onClick: (Bool) -> Void
    @State private var knob: CGSize = .zero
    @State private var started: Date?

    var body: some View {
        let radius = 58 * s
        ZStack {
            Circle().fill(.black.opacity(0.3))
            Circle().stroke(.white.opacity(0.45), lineWidth: 2)
            Circle()
                .fill(.white.opacity(knob == .zero ? 0.35 : 0.65))
                .frame(width: radius, height: radius)
                .offset(knob)
        }
        .frame(width: radius * 2, height: radius * 2)
        .contentShape(Circle().inset(by: -24 * s))
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { value in
                    if started == nil {
                        started = Date()
                        buzz(haptics)
                    }
                    var v = value.translation
                    let length = hypot(v.width, v.height)
                    if length > radius {
                        v = CGSize(width: v.width / length * radius, height: v.height / length * radius)
                    }
                    knob = v
                    // Screen y grows down; the engine expects GameController's up = +1.
                    onMove(SIMD2(Float(v.width / radius), Float(-v.height / radius)))
                }
                .onEnded { value in
                    let moved = hypot(value.translation.width, value.translation.height)
                    if let started, moved < 6, Date().timeIntervalSince(started) < 0.25 {
                        onClick(true)
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) { onClick(false) }
                    }
                    self.started = nil
                    withAnimation(.spring(duration: 0.18)) { knob = .zero }
                    onMove(.zero)
                }
        )
    }
}
