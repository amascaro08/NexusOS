// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import simd
import SwiftUI
import UIKit

/// The on-screen Xbox controller. Built on raw UIKit touches so a press registers the
/// instant a finger lands (no gesture recogniser waits to decide what the touch is).
/// Every finger is tracked on its own: sticks, buttons and triggers work together, and
/// a finger sliding across the face buttons or D-pad rolls from one to the next.
struct TouchController: UIViewRepresentable {
    let state: TouchPadState
    var opacity: Double = 0.55
    var scale: Double = 1.0
    var haptics = true
    /// Lower-half layout on a half-folded iPhone Duo: nothing covers the picture.
    var dedicated = false

    func makeUIView(context: Context) -> TouchPadView {
        let view = TouchPadView(state: state)
        update(view)
        return view
    }

    func updateUIView(_ view: TouchPadView, context: Context) { update(view) }

    static func dismantleUIView(_ view: TouchPadView, coordinator: Void) { view.releaseAll() }

    private func update(_ view: TouchPadView) {
        view.controlAlpha = CGFloat(opacity)
        view.userScale = CGFloat(scale)
        view.haptics = haptics
        view.dedicated = dedicated
    }
}

// MARK: - Controls

private enum ControlKind: Equatable {
    case button(PadButtons, PadStyle)
    case leftTrigger, rightTrigger
    case leftStick, rightStick
    case dpad
}

private enum PadStyle: Equatable { case face, bumper, small, trigger }

/// One drawn control. It never handles touches itself; `TouchPadView` routes them.
private final class PadControl: UIView {
    let kind: ControlKind
    var label = ""
    var symbol: String?
    var tint: UIColor = .white
    var pressed = false { didSet { if pressed != oldValue { setNeedsDisplay() } } }
    /// D-pad directions held, or stick deflection (-1…1, screen axes).
    var dpad: PadButtons = [] { didSet { if dpad != oldValue { setNeedsDisplay() } } }
    var knob = CGPoint.zero { didSet { if knob != oldValue { setNeedsDisplay() } } }

    init(_ kind: ControlKind) {
        self.kind = kind
        super.init(frame: .zero)
        isOpaque = false
        isUserInteractionEnabled = false
        contentMode = .redraw
    }

    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ rect: CGRect) {
        let b = bounds
        switch kind {
        case .button(_, let style):
            drawButton(style, in: b)
        case .leftTrigger, .rightTrigger:
            drawButton(.trigger, in: b)
        case .leftStick, .rightStick:
            let ring = UIBezierPath(ovalIn: b.insetBy(dx: 1.5, dy: 1.5))
            UIColor.black.withAlphaComponent(0.3).setFill(); ring.fill()
            UIColor.white.withAlphaComponent(0.45).setStroke(); ring.lineWidth = 2; ring.stroke()
            let r = b.width * 0.25
            let c = CGPoint(x: b.midX + knob.x * b.width * 0.3, y: b.midY + knob.y * b.width * 0.3)
            let k = UIBezierPath(ovalIn: CGRect(x: c.x - r, y: c.y - r, width: r * 2, height: r * 2))
            UIColor.white.withAlphaComponent(knob == .zero ? 0.4 : 0.75).setFill(); k.fill()
        case .dpad:
            drawDpad(in: b)
        }
    }

    private func drawButton(_ style: PadStyle, in b: CGRect) {
        let path: UIBezierPath
        switch style {
        case .face, .small: path = UIBezierPath(ovalIn: b.insetBy(dx: 1.5, dy: 1.5))
        case .bumper: path = UIBezierPath(roundedRect: b.insetBy(dx: 1, dy: 1), cornerRadius: b.height * 0.32)
        case .trigger:
            path = UIBezierPath(roundedRect: b.insetBy(dx: 1, dy: 1),
                                byRoundingCorners: [.topLeft, .topRight],
                                cornerRadii: CGSize(width: b.height * 0.45, height: b.height * 0.45))
        }
        let fill: UIColor = switch style {
        case .face: pressed ? tint.withAlphaComponent(0.85) : UIColor.black.withAlphaComponent(0.35)
        case .small: pressed ? UIColor.white.withAlphaComponent(0.6) : UIColor.black.withAlphaComponent(0.35)
        default: UIColor.white.withAlphaComponent(pressed ? 0.5 : 0.16)
        }
        fill.setFill(); path.fill()
        (style == .face ? tint : UIColor.white).withAlphaComponent(0.8).setStroke()
        path.lineWidth = style == .face ? 2.5 : 1.5
        path.stroke()

        let textColor: UIColor = style == .face ? (pressed ? .black : tint) : .white
        if let symbol, let image = UIImage(systemName: symbol,
                                            withConfiguration: UIImage.SymbolConfiguration(pointSize: b.height * 0.36, weight: .semibold))?
            .withTintColor(textColor, renderingMode: .alwaysOriginal) {
            image.draw(at: CGPoint(x: b.midX - image.size.width / 2, y: b.midY - image.size.height / 2))
        } else if !label.isEmpty {
            let size = style == .face ? b.height * 0.42 : b.height * 0.38
            let font = UIFont.systemFont(ofSize: size, weight: .bold).rounded
            let text = NSAttributedString(string: label, attributes: [.font: font, .foregroundColor: textColor])
            let t = text.size()
            text.draw(at: CGPoint(x: b.midX - t.width / 2, y: b.midY - t.height / 2))
        }
    }

    private func drawDpad(in b: CGRect) {
        let arm = b.width / 3
        func rect(_ dx: CGFloat, _ dy: CGFloat) -> CGRect {
            CGRect(x: b.minX + arm * dx, y: b.minY + arm * dy, width: arm, height: arm)
        }
        let cross = UIBezierPath()
        for r in [rect(1, 0), rect(0, 1), rect(1, 1), rect(2, 1), rect(1, 2)] {
            cross.append(UIBezierPath(roundedRect: r, cornerRadius: arm * 0.18))
        }
        UIColor.black.withAlphaComponent(0.35).setFill(); cross.fill()
        UIColor.white.withAlphaComponent(0.55).setStroke(); cross.lineWidth = 1.5; cross.stroke()
        UIColor.white.withAlphaComponent(0.75).setFill()
        if dpad.contains(.dpadUp) { UIBezierPath(roundedRect: rect(1, 0), cornerRadius: arm * 0.18).fill() }
        if dpad.contains(.dpadDown) { UIBezierPath(roundedRect: rect(1, 2), cornerRadius: arm * 0.18).fill() }
        if dpad.contains(.dpadLeft) { UIBezierPath(roundedRect: rect(0, 1), cornerRadius: arm * 0.18).fill() }
        if dpad.contains(.dpadRight) { UIBezierPath(roundedRect: rect(2, 1), cornerRadius: arm * 0.18).fill() }
    }
}

private extension UIFont {
    var rounded: UIFont {
        guard let d = fontDescriptor.withDesign(.rounded) else { return self }
        return UIFont(descriptor: d, size: pointSize)
    }
}

// MARK: - Pad view

final class TouchPadView: UIView {
    private let state: TouchPadState
    private var controls: [PadControl] = []
    /// Which control each finger is on, and where a stick finger started.
    private var owners: [ObjectIdentifier: PadControl] = [:]
    private var stickOrigin: [ObjectIdentifier: (CGPoint, TimeInterval)] = [:]
    private let light = UIImpactFeedbackGenerator(style: .light)
    private let medium = UIImpactFeedbackGenerator(style: .medium)

    var controlAlpha: CGFloat = 0.55 { didSet { controls.forEach { $0.alpha = controlAlpha } } }
    var userScale: CGFloat = 1 { didSet { if userScale != oldValue { setNeedsLayout() } } }
    var haptics = true
    var dedicated = false { didSet { if dedicated != oldValue { setNeedsLayout() } } }

    init(state: TouchPadState) {
        self.state = state
        super.init(frame: .zero)
        backgroundColor = .clear
        isMultipleTouchEnabled = true
        isExclusiveTouch = false

        func button(_ b: PadButtons, _ style: PadStyle, _ label: String = "", symbol: String? = nil,
                    tint: UIColor = .white) {
            let c = PadControl(.button(b, style))
            c.label = label
            c.symbol = symbol
            c.tint = tint
            controls.append(c)
        }
        let lt = PadControl(.leftTrigger); lt.label = "LT"; controls.append(lt)
        let rt = PadControl(.rightTrigger); rt.label = "RT"; controls.append(rt)
        button(.leftShoulder, .bumper, "LB")
        button(.rightShoulder, .bumper, "RB")
        button(.y, .face, "Y", tint: UIColor(red: 1, green: 0.78, blue: 0.2, alpha: 1))
        button(.x, .face, "X", tint: UIColor(red: 0.3, green: 0.58, blue: 1, alpha: 1))
        button(.b, .face, "B", tint: UIColor(red: 1, green: 0.32, blue: 0.32, alpha: 1))
        button(.a, .face, "A", tint: UIColor(red: 0.3, green: 0.85, blue: 0.35, alpha: 1))
        button(.view, .small, symbol: "rectangle.on.rectangle")
        button(.nexus, .small, symbol: "xbox.logo")
        button(.menu, .small, symbol: "line.3.horizontal")
        controls.append(PadControl(.leftStick))
        controls.append(PadControl(.rightStick))
        controls.append(PadControl(.dpad))
        controls.forEach { addSubview($0); $0.alpha = controlAlpha }
        light.prepare()
        medium.prepare()
    }

    required init?(coder: NSCoder) { fatalError() }

    // MARK: Layout

    override func layoutSubviews() {
        super.layoutSubviews()
        let size = bounds.size
        guard size.width > 0, size.height > 0 else { return }
        let s = min(max(min(size.width / 760, size.height / 360), 0.72), 1.35) * userScale
        let safe = safeAreaInsets
        let left = max(safe.left, 0) + 22 * s
        let right = size.width - max(safe.right, 0) - 22 * s
        let top = (dedicated ? 10 : max(safe.top, 0) + 14) * s
        let bottom = size.height - max(safe.bottom, 0) - 14 * s

        for c in controls {
            switch c.kind {
            case .leftTrigger:
                c.frame = CGRect(x: left, y: top, width: 92 * s, height: 44 * s)
            case .rightTrigger:
                c.frame = CGRect(x: right - 92 * s, y: top, width: 92 * s, height: 44 * s)
            case .button(.leftShoulder, _):
                c.frame = CGRect(x: left, y: top + 52 * s, width: 92 * s, height: 38 * s)
            case .button(.rightShoulder, _):
                c.frame = CGRect(x: right - 92 * s, y: top + 52 * s, width: 92 * s, height: 38 * s)
            case .leftStick:
                let d = 124 * s
                c.frame = CGRect(x: left, y: bottom - d - 118 * s, width: d, height: d)
            case .dpad:
                let d = 116 * s
                c.frame = CGRect(x: left + 96 * s, y: bottom - d, width: d, height: d)
            case .rightStick:
                let d = 124 * s
                c.frame = CGRect(x: right - d - 104 * s, y: bottom - d, width: d, height: d)
            case .button(let b, .face):
                let f = 60 * s, gap = 62 * s
                let cx = right - 30 * s - gap, cy = bottom - 128 * s - gap
                let (dx, dy): (CGFloat, CGFloat) = switch b {
                case .y: (0, -gap)
                case .x: (-gap, 0)
                case .b: (gap, 0)
                default: (0, gap)
                }
                c.frame = CGRect(x: cx + dx - f / 2, y: cy + dy - f / 2, width: f, height: f)
            case .button(let b, .small):
                let d = 42 * s, gap = 62 * s
                let index: CGFloat = b == .view ? -1 : b == .nexus ? 0 : 1
                c.frame = CGRect(x: size.width / 2 + index * gap - d / 2, y: bottom - d - 6 * s, width: d, height: d)
            default:
                break
            }
        }
    }

    // MARK: Touch routing

    /// The control a point belongs to. Hit areas are generous, and the nearest
    /// control wins, so near-misses between buttons still land.
    private func control(at p: CGPoint) -> PadControl? {
        var best: (PadControl, CGFloat)?
        for c in controls {
            let slop: CGFloat
            switch c.kind {
            case .leftStick, .rightStick: slop = c.bounds.width * 0.45
            case .dpad: slop = c.bounds.width * 0.2
            default: slop = 14
            }
            let area = c.frame.insetBy(dx: -slop, dy: -slop)
            guard area.contains(p) else { continue }
            let d = hypot(p.x - c.frame.midX, p.y - c.frame.midY)
            if best == nil || d < best!.1 { best = (c, d) }
        }
        return best?.0
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        // Empty space passes through, so taps there still reach the player.
        control(at: point) != nil
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches {
            let p = t.location(in: self)
            guard let c = control(at: p) else { continue }
            let id = ObjectIdentifier(t)
            owners[id] = c
            switch c.kind {
            case .leftStick, .rightStick:
                stickOrigin[id] = (p, t.timestamp)
                buzz(light)
            default:
                engage(c, at: p, began: true)
            }
        }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches {
            let id = ObjectIdentifier(t)
            guard let c = owners[id] else { continue }
            let p = t.location(in: self)
            switch c.kind {
            case .leftStick, .rightStick:
                guard let origin = stickOrigin[id]?.0 else { continue }
                let radius = c.bounds.width * 0.42
                var v = CGPoint(x: (p.x - origin.x) / radius, y: (p.y - origin.y) / radius)
                let len = hypot(v.x, v.y)
                if len > 1 { v = CGPoint(x: v.x / len, y: v.y / len) }
                c.knob = v
                // Screen y grows down; the engine expects GameController's up = +1.
                let value = SIMD2<Float>(Float(v.x), Float(-v.y))
                if c.kind == .leftStick { state.left = value } else { state.right = value }
            case .dpad:
                engage(c, at: p, began: false)
            case .button(_, .face):
                // Roll across the face buttons without lifting.
                if let other = control(at: p), other !== c, case .button(_, .face) = other.kind {
                    release(c)
                    owners[id] = other
                    engage(other, at: p, began: true)
                }
            default:
                break
            }
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { finish(touches) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { finish(touches) }

    private func finish(_ touches: Set<UITouch>) {
        for t in touches {
            let id = ObjectIdentifier(t)
            guard let c = owners.removeValue(forKey: id) else { continue }
            if let start = stickOrigin[id] { click(c, t, start.0, start.1) }
            stickOrigin.removeValue(forKey: id)
            // Another finger may still hold the same control.
            if !owners.values.contains(where: { $0 === c }) { release(c) }
        }
    }

    /// A quick tap on a stick clicks it (L3 / R3).
    private func click(_ c: PadControl, _ t: UITouch, _ origin: CGPoint, _ time: TimeInterval) {
        let p = t.location(in: self)
        guard hypot(p.x - origin.x, p.y - origin.y) < 8, t.timestamp - time < 0.25 else { return }
        let b: PadButtons = c.kind == .leftStick ? .leftThumb : .rightThumb
        state.buttons.insert(b)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) { [state] in state.buttons.remove(b) }
    }

    private func engage(_ c: PadControl, at p: CGPoint, began: Bool) {
        switch c.kind {
        case .button(let b, _):
            state.buttons.insert(b)
            c.pressed = true
            buzz(light)
        case .leftTrigger:
            state.leftTrigger = 1; c.pressed = true; buzz(medium)
        case .rightTrigger:
            state.rightTrigger = 1; c.pressed = true; buzz(medium)
        case .dpad:
            let local = convert(p, to: c)
            let now = dpadDirections(local, size: c.bounds.size)
            if now != c.dpad {
                state.buttons.subtract(c.dpad.subtracting(now))
                state.buttons.formUnion(now)
                if !now.subtracting(c.dpad).isEmpty { buzz(light) }
                c.dpad = now
            }
        default:
            break
        }
    }

    private func release(_ c: PadControl) {
        switch c.kind {
        case .button(let b, _): state.buttons.remove(b)
        case .leftTrigger: state.leftTrigger = 0
        case .rightTrigger: state.rightTrigger = 0
        case .leftStick: state.left = .zero; c.knob = .zero
        case .rightStick: state.right = .zero; c.knob = .zero
        case .dpad: state.buttons.subtract(c.dpad); c.dpad = []
        }
        c.pressed = false
    }

    func releaseAll() {
        controls.forEach(release)
        owners.removeAll()
        stickOrigin.removeAll()
        state.reset()
    }

    private func dpadDirections(_ p: CGPoint, size: CGSize) -> PadButtons {
        let v = CGVector(dx: p.x - size.width / 2, dy: p.y - size.height / 2)
        guard hypot(v.dx, v.dy) > size.width * 0.1 else { return [] }
        let angle = atan2(-v.dy, v.dx) * 180 / .pi  // 0 = right, 90 = up
        var out: PadButtons = []
        if angle > 22.5 && angle < 157.5 { out.insert(.dpadUp) }
        if angle < -22.5 && angle > -157.5 { out.insert(.dpadDown) }
        if abs(angle) < 67.5 { out.insert(.dpadRight) }
        if abs(angle) > 112.5 { out.insert(.dpadLeft) }
        return out
    }

    private func buzz(_ generator: UIImpactFeedbackGenerator) {
        guard haptics else { return }
        generator.impactOccurred()
        generator.prepare()
    }
}
