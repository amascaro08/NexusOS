// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import simd
import SwiftUI
import UIKit

/// The on-screen controller. Draws any `TouchLayout` (the standard pad, presets,
/// community layouts for a game, or the player's own) on raw UIKit touches, so a press
/// registers the instant a finger lands. Every finger is tracked on its own; a finger
/// sliding across the face buttons or D-pad rolls from one to the next.
///
/// In edit mode, touches pick up and move controls instead of playing.
struct TouchController: UIViewRepresentable {
    let state: TouchPadState
    var layout: TouchLayout = .standard
    var opacity: Double = 0.55
    var scale: Double = 1.0
    var haptics = true
    /// Lower-half layout on a half-folded iPhone Duo: nothing covers the picture.
    var dedicated = false
    var editing = false
    var selected: String?
    /// The latest layout hint from the game (Xbox touch layout switching).
    var hint: TouchHint?
    var onSelect: (String?) -> Void = { _ in }
    var onEdit: (TouchLayout) -> Void = { _ in }

    func makeUIView(context: Context) -> TouchPadView {
        let view = TouchPadView(state: state)
        update(view)
        return view
    }

    func updateUIView(_ view: TouchPadView, context: Context) { update(view) }

    static func dismantleUIView(_ view: TouchPadView, coordinator: Void) { view.releaseAll() }

    private func update(_ view: TouchPadView) {
        view.onSelect = onSelect
        view.onEdit = onEdit
        view.controlAlpha = CGFloat(opacity)
        view.userScale = CGFloat(scale)
        view.haptics = haptics
        view.dedicated = dedicated
        view.editing = editing
        view.selected = selected
        view.layout = layout
        if let hint { view.apply(hint) }
    }
}

// MARK: - Control view

/// One drawn control. It never handles touches itself; `TouchPadView` routes them.
private final class PadControl: UIView {
    var spec: TouchControl { didSet { if spec != oldValue { setNeedsDisplay() } } }
    var pressed = false { didSet { if pressed != oldValue { setNeedsDisplay() } } }
    var selected = false { didSet { if selected != oldValue { setNeedsDisplay() } } }
    var dpad: PadButtons = [] { didSet { if dpad != oldValue { setNeedsDisplay() } } }
    /// Stick deflection (-1…1, screen axes).
    var knob = CGPoint.zero { didSet { if knob != oldValue { setNeedsDisplay() } } }

    init(_ spec: TouchControl) {
        self.spec = spec
        super.init(frame: .zero)
        isOpaque = false
        isUserInteractionEnabled = false
        contentMode = .redraw
    }

    required init?(coder: NSCoder) { fatalError() }

    private static let faceTints: [String: UIColor] = [
        "gamepadA": UIColor(red: 0.3, green: 0.85, blue: 0.35, alpha: 1),
        "gamepadB": UIColor(red: 1, green: 0.32, blue: 0.32, alpha: 1),
        "gamepadX": UIColor(red: 0.3, green: 0.58, blue: 1, alpha: 1),
        "gamepadY": UIColor(red: 1, green: 0.78, blue: 0.2, alpha: 1),
    ]

    var isFace: Bool {
        spec.kind == .button && spec.actions.count == 1 && Self.faceTints[spec.actions[0]] != nil
    }

    override func draw(_ rect: CGRect) {
        let b = bounds
        switch spec.kind {
        case .button: drawButton(in: b)
        case .stick: drawStick(in: b)
        case .touchpad:
            if spec.size <= 80 { drawButton(in: b) } else { drawTouchpad(in: b) }
        case .dpad: drawDpad(in: b)
        }
        if selected {
            let ring = UIBezierPath(roundedRect: b.insetBy(dx: 1, dy: 1), cornerRadius: min(b.width, b.height) / 2)
            ring.lineWidth = 3
            ring.setLineDash([6, 4], count: 2, phase: 0)
            UIColor.systemGreen.setStroke()
            ring.stroke()
        }
    }

    private func drawButton(in b: CGRect) {
        let round = spec.aspect == 1
        let path = round
            ? UIBezierPath(ovalIn: b.insetBy(dx: 1.5, dy: 1.5))
            : UIBezierPath(roundedRect: b.insetBy(dx: 1, dy: 1), cornerRadius: min(b.width, b.height) * 0.32)
        let tint = isFace ? Self.faceTints[spec.actions[0]]! : UIColor.white
        let fill: UIColor = isFace
            ? (pressed ? tint.withAlphaComponent(0.85) : UIColor.black.withAlphaComponent(0.35))
            : (pressed ? UIColor.white.withAlphaComponent(0.55) : UIColor.black.withAlphaComponent(0.32))
        fill.setFill(); path.fill()
        tint.withAlphaComponent(0.8).setStroke()
        path.lineWidth = isFace ? 2.5 : 1.5
        path.stroke()

        let ink: UIColor = isFace ? (pressed ? .black : tint) : (pressed ? .black : .white)
        let symbol = TouchAction.symbol(spec.icon, actions: spec.actions)
            ?? (spec.actions.isEmpty && !spec.layers.isEmpty ? "square.stack.3d.up.fill" : nil)
        let side = min(b.width, b.height)
        if let file = spec.image, let picture = Self.picture(file) {
            let s = side * 0.62
            let a = picture.size.width / max(picture.size.height, 1)
            let size = a >= 1 ? CGSize(width: s, height: s / a) : CGSize(width: s * a, height: s)
            picture.draw(in: CGRect(x: b.midX - size.width / 2, y: b.midY - size.height / 2,
                                    width: size.width, height: size.height),
                         blendMode: .normal, alpha: pressed ? 0.7 : 1)
        } else if let symbol, let image = UIImage(systemName: symbol,
                                            withConfiguration: UIImage.SymbolConfiguration(pointSize: side * 0.36, weight: .semibold))?
            .withTintColor(ink, renderingMode: .alwaysOriginal) {
            image.draw(at: CGPoint(x: b.midX - image.size.width / 2, y: b.midY - image.size.height / 2))
        } else {
            let text = spec.label ?? TouchAction.label(for: spec.actions)
            guard !text.isEmpty else { return }
            let font = UIFont.systemFont(ofSize: side * (isFace ? 0.42 : 0.36), weight: .bold).rounded
            let string = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: ink])
            let t = string.size()
            string.draw(at: CGPoint(x: b.midX - t.width / 2, y: b.midY - t.height / 2))
        }
    }

    /// Pictures from official layout bundles, read once.
    private static var pictures: [String: UIImage] = [:]
    private static func picture(_ file: String) -> UIImage? {
        if let cached = pictures[file] { return cached }
        guard let image = UIImage(contentsOfFile: file) else { return nil }
        pictures[file] = image
        return image
    }

    private func drawStick(in b: CGRect) {
        let ring = UIBezierPath(ovalIn: b.insetBy(dx: 1.5, dy: 1.5))
        UIColor.black.withAlphaComponent(0.3).setFill(); ring.fill()
        UIColor.white.withAlphaComponent(0.45).setStroke(); ring.lineWidth = 2; ring.stroke()
        let r = b.width * 0.25
        let c = CGPoint(x: b.midX + knob.x * b.width * 0.3, y: b.midY + knob.y * b.width * 0.3)
        let k = UIBezierPath(ovalIn: CGRect(x: c.x - r, y: c.y - r, width: r * 2, height: r * 2))
        UIColor.white.withAlphaComponent(knob == .zero ? 0.4 : 0.75).setFill(); k.fill()
        if let symbol = TouchAction.symbol(spec.icon, actions: []),
           let image = UIImage(systemName: symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: r * 0.8, weight: .semibold))?
            .withTintColor(.black.withAlphaComponent(0.6), renderingMode: .alwaysOriginal) {
            image.draw(at: CGPoint(x: c.x - image.size.width / 2, y: c.y - image.size.height / 2))
        }
    }

    private func drawTouchpad(in b: CGRect) {
        let path = UIBezierPath(roundedRect: b.insetBy(dx: 2, dy: 2), cornerRadius: 28)
        UIColor.white.withAlphaComponent(pressed ? 0.12 : 0.04).setFill(); path.fill()
        path.lineWidth = 1.5
        path.setLineDash([8, 6], count: 2, phase: 0)
        UIColor.white.withAlphaComponent(0.35).setStroke(); path.stroke()
        let symbol = TouchAction.symbol(spec.icon, actions: []) ?? "hand.draw"
        if let image = UIImage(systemName: symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: 26, weight: .regular))?
            .withTintColor(.white.withAlphaComponent(0.4), renderingMode: .alwaysOriginal) {
            image.draw(at: CGPoint(x: b.midX - image.size.width / 2, y: b.midY - image.size.height / 2))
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
    /// What one control is currently contributing.
    private struct Held {
        var buttons: PadButtons = []
        var leftTrigger: Float = 0
        var rightTrigger: Float = 0
        var left: SIMD2<Float> = .zero
        var right: SIMD2<Float> = .zero
    }

    private let state: TouchPadState
    private var views: [String: PadControl] = [:]
    private var visible: [PadControl] = []
    private var owners: [ObjectIdentifier: PadControl] = [:]
    private var touchStart: [ObjectIdentifier: (CGPoint, TimeInterval)] = [:]
    private var lastPoint: [ObjectIdentifier: CGPoint] = [:]
    private var held: [String: Held] = [:]
    /// Toggle buttons that are latched on.
    private var latched: Set<String> = []
    private var heldLayers: [String: Set<String>] = [:]
    private var toggledLayers: Set<String> = []
    private var dragOffset: CGPoint = .zero
    private let light = UIImpactFeedbackGenerator(style: .light)
    private let medium = UIImpactFeedbackGenerator(style: .medium)

    var onSelect: (String?) -> Void = { _ in }
    var onEdit: (TouchLayout) -> Void = { _ in }
    private var lastHint = -1
    var layout: TouchLayout = .standard { didSet { if layout != oldValue { rebuild(oldValue) } } }
    var controlAlpha: CGFloat = 0.55 { didSet { if controlAlpha != oldValue { applyAlpha() } } }
    var userScale: CGFloat = 1 { didSet { if userScale != oldValue { setNeedsLayout() } } }
    var haptics = true
    var dedicated = false { didSet { if dedicated != oldValue { setNeedsLayout() } } }
    var editing = false {
        didSet {
            guard editing != oldValue else { return }
            releaseAll()
            applyAlpha()
            refreshVisible()
        }
    }
    var selected: String? {
        didSet { views.values.forEach { $0.selected = $0.spec.id == selected } }
    }

    init(state: TouchPadState) {
        self.state = state
        super.init(frame: .zero)
        backgroundColor = .clear
        isMultipleTouchEnabled = true
        isExclusiveTouch = false
        light.prepare()
        medium.prepare()
        rebuild(nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    private var activeLayers: Set<String> {
        toggledLayers.union(heldLayers.values.reduce(into: Set<String>()) { $0.formUnion($1) })
    }

    private func rebuild(_ old: TouchLayout?) {
        if old?.id != layout.id {
            releaseAll()
            toggledLayers = []
            lastHint = -1
        }
        let ids = Set(layout.controls.map(\.id))
        for (id, v) in views where !ids.contains(id) {
            v.removeFromSuperview()
            views.removeValue(forKey: id)
        }
        for spec in layout.controls {
            if let v = views[spec.id] {
                v.spec = spec
            } else {
                let v = PadControl(spec)
                views[spec.id] = v
                addSubview(v)
            }
        }
        applyAlpha()
        refreshVisible()
    }

    private func applyAlpha() {
        for v in views.values {
            v.alpha = editing ? (v.spec.hidden ? 0.25 : 0.95) : controlAlpha
        }
    }

    /// Base controls, minus those an active layer replaces, plus the active layers'.
    private func refreshVisible() {
        let layers = editing ? [] : activeLayers
        let replaced = Set(layout.controls.filter { c in c.layer.map { layers.contains($0) } ?? false }.compactMap(\.slot))
        var shown: [PadControl] = []
        for spec in layout.controls {
            guard let v = views[spec.id] else { continue }
            let show: Bool
            if let layer = spec.layer {
                show = layers.contains(layer)
            } else {
                show = (editing || !spec.hidden) && !(spec.slot.map { replaced.contains($0) } ?? false)
            }
            v.isHidden = !show
            if show { shown.append(v) } else if !editing { release(v) }
        }
        visible = shown
        var gyro = layout.gyro
        for layer in layers { if let g = layout.layerGyro[layer] { gyro = g } }
        state.layoutGyro = gyro
        setNeedsLayout()
    }

    // MARK: Layout

    private var designScale: CGFloat {
        let size = bounds.size
        let fit = min(max(min(size.width / 760, size.height / 360), 0.72), 1.35)
        return fit * userScale * (dedicated ? 1.08 : 1)
    }

    private func anchorPoint(_ anchor: TouchAnchor) -> CGPoint {
        let safe = safeAreaInsets
        let top = dedicated ? 0 : max(safe.top, 0)
        let x: CGFloat = switch anchor {
        case .topLeft, .bottomLeft: max(safe.left, 0)
        case .topCenter, .bottomCenter: bounds.midX
        case .topRight, .bottomRight: bounds.width - max(safe.right, 0)
        }
        let y: CGFloat = switch anchor {
        case .topLeft, .topCenter, .topRight: top
        default: bounds.height - max(safe.bottom, 0)
        }
        return CGPoint(x: x, y: y)
    }

    private func frame(for spec: TouchControl) -> CGRect {
        let s = designScale
        let a = anchorPoint(spec.anchor)
        let w = spec.size * s, h = spec.size * spec.aspect * s
        var c = CGPoint(x: a.x + spec.x * s, y: a.y + spec.y * s)
        // Keep everything on screen, whatever the layout was designed for.
        c.x = min(max(c.x, w / 2 + 2), bounds.width - w / 2 - 2)
        c.y = min(max(c.y, h / 2 + 2), bounds.height - h / 2 - 2)
        return CGRect(x: c.x - w / 2, y: c.y - h / 2, width: w, height: h)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.width > 0, bounds.height > 0 else { return }
        for v in views.values where !v.isHidden { v.frame = frame(for: v.spec) }
    }

    // MARK: Hit testing

    /// The control under a point. Hit areas are generous and the nearest wins, so
    /// near-misses between buttons still land.
    private func control(at p: CGPoint) -> PadControl? {
        var best: (PadControl, CGFloat)?
        for c in visible.reversed() {
            let slop: CGFloat = switch c.spec.kind {
            case .stick: c.bounds.width * 0.45
            case .dpad: c.bounds.width * 0.2
            case .touchpad: 4
            case .button: 14
            }
            guard c.frame.insetBy(dx: -slop, dy: -slop).contains(p) else { continue }
            let d = hypot(p.x - c.frame.midX, p.y - c.frame.midY)
            if best == nil || d < best!.1 { best = (c, d) }
        }
        return best?.0
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        // Empty space passes through, so taps there still reach the player.
        editing || control(at: point) != nil
    }

    // MARK: Touches

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches {
            let p = t.location(in: self)
            let id = ObjectIdentifier(t)
            if editing {
                let c = control(at: p)
                onSelect(c?.spec.id)
                if let c {
                    owners[id] = c
                    dragOffset = CGPoint(x: c.center.x - p.x, y: c.center.y - p.y)
                    buzz(light)
                }
                continue
            }
            guard let c = control(at: p) else { continue }
            owners[id] = c
            touchStart[id] = (p, t.timestamp)
            lastPoint[id] = p
            switch c.spec.kind {
            case .stick:
                buzz(light)
            case .touchpad:
                c.pressed = true
                hold(c, actions: true)
            case .dpad:
                engageDpad(c, at: p)
            case .button:
                press(c)
            }
        }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches {
            let id = ObjectIdentifier(t)
            guard let c = owners[id] else { continue }
            let p = t.location(in: self)
            if editing {
                c.center = CGPoint(x: p.x + dragOffset.x, y: p.y + dragOffset.y)
                continue
            }
            switch c.spec.kind {
            case .stick:
                guard let origin = touchStart[id]?.0 else { continue }
                let radius = c.bounds.width * 0.42
                let raw = CGPoint(x: (p.x - origin.x) / radius, y: (p.y - origin.y) / radius)
                let len = hypot(raw.x, raw.y)
                let v = len > 1 ? CGPoint(x: raw.x / len, y: raw.y / len) : raw
                c.knob = v
                // Screen y grows down; the engine expects GameController's up = +1.
                var h = held[c.spec.id] ?? Held()
                let value = SIMD2<Float>(Float(v.x), Float(-v.y))
                if c.spec.output == "rightJoystick" { h.right = value } else { h.left = value }
                // Pulled past the threshold (e.g. sprint): the stick's actions fire.
                if let threshold = c.spec.actionThreshold {
                    let on = Double(len) >= threshold
                    let (b, lt, rt) = Self.resolve(c.spec.actions)
                    if on, h.buttons.isEmpty, !b.isEmpty || lt > 0 || rt > 0 { buzz(medium) }
                    h.buttons = on ? b : []
                    h.leftTrigger = on ? lt : 0
                    h.rightTrigger = on ? rt : 0
                }
                held[c.spec.id] = h
                recompute()
            case .touchpad:
                if let last = lastPoint[id] {
                    let delta = SIMD2<Float>(Float(p.x - last.x), Float(last.y - p.y)) * Float(c.spec.sensitivity)
                    if c.spec.output == "leftJoystick" { state.lookLeft += delta } else { state.lookRight += delta }
                }
                lastPoint[id] = p
            case .dpad:
                engageDpad(c, at: p)
            case .button:
                // Roll across the face buttons without lifting. Rolling onto a button
                // presses it but doesn't switch modes.
                if c.isFace, !c.spec.toggle, let other = control(at: p), other !== c, other.isFace {
                    release(c)
                    owners[id] = other
                    press(other, switching: false)
                }
            }
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { finish(touches) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { finish(touches) }

    private func finish(_ touches: Set<UITouch>) {
        for t in touches {
            let id = ObjectIdentifier(t)
            guard let c = owners.removeValue(forKey: id) else { continue }
            if editing {
                commitMove(c)
                continue
            }
            let start = touchStart.removeValue(forKey: id)
            lastPoint.removeValue(forKey: id)
            if c.spec.kind == .stick, let start, c.spec.actionThreshold == nil {
                tapped(c, t, start.0, start.1)
            }
            // Another finger may still hold the same control.
            if !owners.values.contains(where: { $0 === c }) {
                if c.spec.kind == .button, c.spec.toggle { continue }
                release(c)
            }
        }
    }

    // MARK: Actions

    /// Buttons and trigger levels for a list of TAK actions.
    private static func resolve(_ actions: [String]) -> (PadButtons, Float, Float) {
        var b: PadButtons = []
        var lt: Float = 0, rt: Float = 0
        for a in actions {
            if let bit = TouchAction.buttons[a] { b.insert(bit) }
            if a == "leftTrigger" { lt = 1 }
            if a == "rightTrigger" { rt = 1 }
        }
        return (b, lt, rt)
    }

    private func hold(_ c: PadControl, actions: Bool, layers: Bool = true) {
        var h = held[c.spec.id] ?? Held()
        if actions {
            let (b, lt, rt) = Self.resolve(c.spec.actions)
            h.buttons = b
            h.leftTrigger = lt
            h.rightTrigger = rt
            for a in c.spec.actions {
                if let push = TouchAction.stickPush(a) {
                    if push.left { h.left += push.1 } else { h.right += push.1 }
                }
            }
        }
        held[c.spec.id] = h
        if layers, !c.spec.layers.isEmpty {
            heldLayers[c.spec.id] = Set(c.spec.layers)
            refreshVisible()
        }
        recompute()
    }

    private func press(_ c: PadControl, switching: Bool = true) {
        if switching, let flips = c.spec.flips, !flips.isEmpty {
            switchModes(flips)
        }
        let isTrigger = c.spec.actions.contains { $0.hasSuffix("Trigger") }
        if c.spec.toggle {
            // A toggle latches until tapped again (layers and buttons alike).
            if latched.remove(c.spec.id) != nil {
                for l in c.spec.layers { toggledLayers.remove(l) }
                held.removeValue(forKey: c.spec.id)
                c.pressed = false
                refreshVisible()
                recompute()
            } else {
                latched.insert(c.spec.id)
                toggledLayers.formUnion(c.spec.layers)
                c.pressed = true
                hold(c, actions: true, layers: false)
                refreshVisible()
            }
            buzz(medium)
            return
        }
        c.pressed = true
        hold(c, actions: true)
        buzz(isTrigger ? medium : light)
    }

    // MARK: Modes

    /// Turns each mode on, or off when it is on. Modes exclude each other: turning one
    /// on turns the others off.
    private func switchModes(_ flips: [String]) {
        for mode in flips {
            if toggledLayers.remove(mode) == nil {
                toggledLayers.subtract(layout.modes)
                toggledLayers.insert(mode)
            }
        }
        refreshVisible()
        buzz(medium)
    }

    /// A layout hint from the game: the mode it names (by name or by the layout's
    /// `hints`), or the base layout for its default or a layout this one has no mode
    /// for. Asking to hide is ignored; the player decides whether controls show.
    func apply(_ hint: TouchHint) {
        guard hint.seq != lastHint, !editing else { return }
        lastHint = hint.seq
        let modes = layout.modes
        guard !modes.isEmpty, hint.action != .hide else { return }
        let target = hint.action == .show ? layout.mode(forHint: hint.layoutId) : nil
        let next = toggledLayers.subtracting(modes).union(target.map { [$0] } ?? [])
        guard next != toggledLayers else { return }
        toggledLayers = next
        refreshVisible()
    }

    /// A quick tap on a stick: its actions pulse (L3/R3 by default; TAK tap actions
    /// such as "aim" or a layer otherwise).
    private func tapped(_ c: PadControl, _ t: UITouch, _ origin: CGPoint, _ time: TimeInterval) {
        let p = t.location(in: self)
        guard hypot(p.x - origin.x, p.y - origin.y) < 10, t.timestamp - time < 0.25 else { return }
        if !c.spec.layers.isEmpty {
            for l in c.spec.layers {
                if toggledLayers.remove(l) == nil { toggledLayers.insert(l) }
            }
            refreshVisible()
            buzz(medium)
        }
        let resolved = Self.resolve(c.spec.actions)
        var b = resolved.0
        let lt = resolved.1, rt = resolved.2
        if c.spec.actions.isEmpty && c.spec.layers.isEmpty {
            b = c.spec.output == "rightJoystick" ? .rightThumb : .leftThumb
        }
        guard !b.isEmpty || lt > 0 || rt > 0 else { return }
        let key = c.spec.id + ".tap"
        held[key] = Held(buttons: b, leftTrigger: lt, rightTrigger: rt)
        recompute()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.09) { [weak self] in
            self?.held.removeValue(forKey: key)
            self?.recompute()
        }
    }

    private func engageDpad(_ c: PadControl, at p: CGPoint) {
        let local = convert(p, to: c)
        let now = dpadDirections(local, size: c.bounds.size)
        guard now != c.dpad else { return }
        if !now.subtracting(c.dpad).isEmpty { buzz(light) }
        c.dpad = now
        held[c.spec.id] = Held(buttons: now)
        recompute()
    }

    private func release(_ c: PadControl) {
        held.removeValue(forKey: c.spec.id)
        latched.remove(c.spec.id)
        if heldLayers.removeValue(forKey: c.spec.id) != nil { refreshVisible() }
        c.pressed = false
        c.knob = .zero
        c.dpad = []
        recompute()
    }

    func releaseAll() {
        held.removeAll()
        latched.removeAll()
        heldLayers.removeAll()
        owners.removeAll()
        touchStart.removeAll()
        lastPoint.removeAll()
        for v in views.values { v.pressed = false; v.knob = .zero; v.dpad = [] }
        state.reset()
    }

    /// Rebuilds the pad state from what every control contributes.
    private func recompute() {
        var b: PadButtons = []
        var lt: Float = 0, rt: Float = 0
        var left = SIMD2<Float>.zero, right = SIMD2<Float>.zero
        for h in held.values {
            b.formUnion(h.buttons)
            lt = max(lt, h.leftTrigger)
            rt = max(rt, h.rightTrigger)
            left += h.left
            right += h.right
        }
        state.buttons = b
        state.leftTrigger = lt
        state.rightTrigger = rt
        state.left = simd_length(left) > 1 ? simd_normalize(left) : left
        state.right = simd_length(right) > 1 ? simd_normalize(right) : right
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

    // MARK: Editing

    /// Saves a dragged control's new place, pinned to the nearest corner or edge.
    private func commitMove(_ c: PadControl) {
        let p = c.center
        let col = p.x < bounds.width / 3 ? 0 : p.x > bounds.width * 2 / 3 ? 2 : 1
        let top = p.y < bounds.height / 2
        let anchor: TouchAnchor = switch (col, top) {
        case (0, true): .topLeft
        case (1, true): .topCenter
        case (2, true): .topRight
        case (0, false): .bottomLeft
        case (1, false): .bottomCenter
        default: .bottomRight
        }
        let a = anchorPoint(anchor)
        let s = designScale
        guard let index = layout.controls.firstIndex(where: { $0.id == c.spec.id }) else { return }
        var updated = layout
        updated.controls[index].anchor = anchor
        updated.controls[index].x = Double((p.x - a.x) / s)
        updated.controls[index].y = Double((p.y - a.y) / s)
        onEdit(updated)
    }

    private func buzz(_ generator: UIImpactFeedbackGenerator) {
        guard haptics else { return }
        generator.impactOccurred()
        generator.prepare()
    }
}
