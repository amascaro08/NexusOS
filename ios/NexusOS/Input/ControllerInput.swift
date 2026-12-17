// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import Combine
import CoreMotion
import GameController
import NexusCore
import simd
import UIKit

/// The on-screen controller's live state. Written by touch handlers, read by the
/// sampling loop; not observable, so presses don't redraw SwiftUI.
final class TouchPadState {
    var buttons: PadButtons = []
    var left = SIMD2<Float>(0, 0)
    var right = SIMD2<Float>(0, 0)
    var leftTrigger: Float = 0
    var rightTrigger: Float = 0
    /// Touchpad finger travel since the last sample (points, up = +y), per stick.
    var lookLeft = SIMD2<Float>(0, 0)
    var lookRight = SIMD2<Float>(0, 0)
    /// Gyro the current layout (or one of its layers) asks for.
    var layoutGyro: GyroSpec?
    /// Whether the on-screen controller is shown (and so should be sent).
    var active = false

    func reset() {
        buttons = []
        left = .zero
        right = .zero
        leftTrigger = 0
        rightTrigger = 0
        lookLeft = .zero
        lookRight = .zero
    }
}

/// How the gyroscope is used (besides what a touch layout asks for).
enum GyroMode: String, Codable, CaseIterable, Identifiable {
    case off, aim, aimWhileAiming, steer
    var id: String { rawValue }
    var label: String {
        switch self {
        case .off: "Off"
        case .aim: "Aim (always)"
        case .aimWhileAiming: "Aim while holding LT"
        case .steer: "Tilt to steer"
        }
    }
}

/// Settings the sampling loop reads every frame.
struct InputTuning: Equatable {
    var gyroMode = GyroMode.off
    var gyroSensitivity: Float = 1
    var invertGyroY = false
    var invertGyroX = false
    var lookSensitivity: Float = 1
    /// Physical button → button it sends.
    var remap: [String: String] = [:]
    /// Ignore small stick and trigger movement (worn or drifting controllers); the rest
    /// of the range is stretched so full tilt still reaches 100%.
    var stickDeadzone: Float = 0
    var triggerDeadzone: Float = 0
}

/// A connected controller, for the UI.
struct PadInfo: Identifiable, Equatable {
    let id: ObjectIdentifier
    let name: String
    /// 0…1, or nil when the controller doesn't report it.
    let battery: Float?
    let charging: Bool
    /// SF Symbols for the face buttons as printed on this controller.
    let glyphs: [String]
    let hasHaptics: Bool
}

/// Game controllers (Xbox, DualSense, MFi and clip-on phone controllers such as
/// Backbone or Kishi), the on-screen controller, touchpad look and gyro aim.
/// Sampled once per display refresh while streaming — up to 120 Hz on ProMotion.
@MainActor
final class ControllerInput: ObservableObject {
    @Published private(set) var pads: [PadInfo] = []
    weak var engine: NexusEngine? {
        didSet { mkb.engine = engine }
    }
    let touch = TouchPadState()
    /// A keyboard and mouse (iPad), as a controller or as they are.
    let mkb = KeyboardMouseInput()
    var tuning = InputTuning()

    private var link: CADisplayLink?
    private var observers: [NSObjectProtocol] = []
    private var mkbChanges: AnyCancellable?
    private var batteryTimer: Timer?
    private let motion = CMMotionManager()
    private var gyroIdleSince: CFTimeInterval = 0
    private var lastSample: CFTimeInterval = 0
    private var remapTable: [(PadButtons, PadButtons)] = []
    private var remapSource: [String: String] = [:]
    /// View + Menu together on a controller (opens the quick menu while playing).
    var onGuide: (() -> Void)?
    private var guideHeld = false
    /// After the menus had the controller, the game gets nothing until it's let go.
    private var holdUntilRest = false

    var names: [String] { pads.map(\.name) }
    var hasController: Bool { !pads.isEmpty }
    var gyroAvailable: Bool { motion.isDeviceMotionAvailable }

    init() {
        let center = NotificationCenter.default
        for name in [Notification.Name.GCControllerDidConnect, .GCControllerDidDisconnect] {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.refresh() }
            })
        }
        refresh()
        mkb.onGuide = { [weak self] in self?.onGuide?() }
        // Views that watch the controllers also redraw for the keyboard and mouse.
        mkbChanges = mkb.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
        batteryTimer = Timer.scheduledTimer(withTimeInterval: 30, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
    }

    func refresh() {
        let pads = GCController.controllers().filter { $0.extendedGamepad != nil }
        let info = pads.map { pad -> PadInfo in
            let g = pad.extendedGamepad!
            let battery = pad.battery
            let level: Float? = battery.flatMap { $0.batteryState == .unknown && $0.batteryLevel == 0 ? nil : $0.batteryLevel }
            return PadInfo(id: ObjectIdentifier(pad), name: pad.vendorName ?? "Controller",
                           battery: level, charging: battery?.batteryState == .charging,
                           glyphs: [g.buttonA, g.buttonB, g.buttonX, g.buttonY].map { $0.sfSymbolsName ?? "circle" },
                           hasHaptics: pad.haptics != nil)
        }
        if info != self.pads { self.pads = info }
        if link != nil {
            claimSystemButtons()
            watchButtons()
        }
    }

    func start() {
        guard link == nil else { return }
        claimSystemButtons()
        watchButtons()
        lastSample = CACurrentMediaTime()
        let link = CADisplayLink(target: DisplayTarget(self), selector: #selector(DisplayTarget.tick))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    func stop() {
        link?.invalidate()
        link = nil
        for pad in GCController.controllers() { pad.extendedGamepad?.valueChangedHandler = nil }
        touch.reset()
        motion.stopDeviceMotionUpdates()
        for pad in GCController.controllers() {
            pad.extendedGamepad?.buttonHome?.preferredSystemGestureState = .enabled
            pad.extendedGamepad?.buttonMenu.preferredSystemGestureState = .enabled
        }
    }

    /// Button presses go out the moment they happen instead of waiting for the next
    /// display refresh (sticks and triggers keep the steady per-refresh rate).
    private func watchButtons() {
        for pad in GCController.controllers() {
            pad.extendedGamepad?.valueChangedHandler = { [weak self] _, element in
                let digital: Bool
                if let button = element as? GCControllerButtonInput {
                    digital = !button.isAnalog
                } else if let pad = element as? GCControllerDirectionPad {
                    digital = !pad.xAxis.isAnalog
                } else {
                    digital = false
                }
                guard digital else { return }
                MainActor.assumeIsolated { self?.sampleNow() }
            }
        }
    }

    /// An extra sample between display refreshes (keeps the look-pad timing honest).
    private func sampleNow() {
        guard link != nil, CACurrentMediaTime() - lastSample > 0.002 else { return }
        sample()
    }

    /// While streaming, the Home (Xbox) and Menu buttons go to the game, not iOS.
    private func claimSystemButtons() {
        for pad in GCController.controllers() {
            pad.extendedGamepad?.buttonHome?.preferredSystemGestureState = .alwaysReceive
            pad.extendedGamepad?.buttonMenu.preferredSystemGestureState = .alwaysReceive
        }
    }

    // MARK: Remapping

    static let remappable: [(String, String, PadButtons)] = [
        ("gamepadA", "A", .a), ("gamepadB", "B", .b), ("gamepadX", "X", .x), ("gamepadY", "Y", .y),
        ("leftBumper", "LB", .leftShoulder), ("rightBumper", "RB", .rightShoulder),
        ("leftThumb", "Left stick click", .leftThumb), ("rightThumb", "Right stick click", .rightThumb),
        ("view", "View", .view), ("menu", "Menu", .menu),
        ("dPadUp", "D-pad up", .dpadUp), ("dPadDown", "D-pad down", .dpadDown),
        ("dPadLeft", "D-pad left", .dpadLeft), ("dPadRight", "D-pad right", .dpadRight),
    ]

    func remapped(_ b: PadButtons) -> PadButtons {
        if remapSource != tuning.remap {
            remapSource = tuning.remap
            let bits = Dictionary(uniqueKeysWithValues: Self.remappable.map { ($0.0, $0.2) })
            remapTable = tuning.remap.compactMap { from, to in
                guard let f = bits[from], let t = bits[to], f != t else { return nil }
                return (f, t)
            }
        }
        guard !remapTable.isEmpty else { return b }
        var out = b
        for (from, _) in remapTable { out.remove(from) }
        for (from, to) in remapTable where b.contains(from) { out.insert(to) }
        return out
    }

    // MARK: Sampling

    fileprivate func sample() {
        guard let engine else { return }
        let now = CACurrentMediaTime()
        let dt = Float(min(max(now - lastSample, 1.0 / 240), 0.1))
        lastSample = now

        // Touchpad look: finger speed → stick deflection.
        let gain = 0.0025 * tuning.lookSensitivity / dt / 10
        let lookL = clampStick(touch.lookLeft * gain)
        let lookR = clampStick(touch.lookRight * gain)
        touch.lookLeft = .zero
        touch.lookRight = .zero

        let pads = GCController.controllers().compactMap(\.extendedGamepad)
        let padLT = pads.first?.leftTrigger.value ?? 0
        let gyro = gyroOutput(aiming: max(padLT, touch.active ? touch.leftTrigger : 0) > 0.3)

        // The keyboard and mouse as a controller ride on player one.
        let keys = mkb.frame(now: now)

        if pads.isEmpty, touch.active || keys != nil {
            var b: PadButtons = []
            var left = SIMD2<Float>(0, 0), right = SIMD2<Float>(0, 0)
            var lt: Float = 0, rt: Float = 0
            if touch.active {
                b = touch.buttons
                left = touch.left + lookL
                right = touch.right + lookR
                lt = touch.leftTrigger
                rt = touch.rightTrigger
            }
            if let keys { merge(keys, &b, &left, &right, &lt, &rt) }
            apply(gyro, &left, &right)
            engine.gamepad(index: 0, buttons: b.rawValue, left: clampStick(left),
                           right: clampStick(right), leftTrigger: lt, rightTrigger: rt)
            return
        }
        // While the menus have the controller (the quick menu, or browsing with the
        // mini player), the game gets a resting controller.
        let paused = PadNavigator.shared.pausesGame
        if paused {
            holdUntilRest = true
        } else if holdUntilRest, pads.allSatisfy(atRest) {
            holdUntilRest = false
        }
        let chord = pads.contains { $0.buttonMenu.isPressed && $0.buttonOptions?.isPressed == true }
        if chord, !guideHeld, !PadNavigator.shared.pausesGame, PadNavigator.shared.gameOwnsController {
            DispatchQueue.main.async { [weak self] in self?.onGuide?() }
        }
        guideHeld = chord
        if holdUntilRest {
            for index in pads.prefix(4).indices {
                engine.gamepad(index: index, buttons: 0, left: .zero, right: .zero, leftTrigger: 0, rightTrigger: 0)
            }
            return
        }
        for (index, pad) in pads.prefix(4).enumerated() {
            var b: PadButtons = []
            if pad.buttonA.isPressed { b.insert(.a) }
            if pad.buttonB.isPressed { b.insert(.b) }
            if pad.buttonX.isPressed { b.insert(.x) }
            if pad.buttonY.isPressed { b.insert(.y) }
            if pad.dpad.up.isPressed { b.insert(.dpadUp) }
            if pad.dpad.down.isPressed { b.insert(.dpadDown) }
            if pad.dpad.left.isPressed { b.insert(.dpadLeft) }
            if pad.dpad.right.isPressed { b.insert(.dpadRight) }
            if pad.leftShoulder.isPressed { b.insert(.leftShoulder) }
            if pad.rightShoulder.isPressed { b.insert(.rightShoulder) }
            if pad.leftThumbstickButton?.isPressed == true { b.insert(.leftThumb) }
            if pad.rightThumbstickButton?.isPressed == true { b.insert(.rightThumb) }
            if pad.buttonMenu.isPressed { b.insert(.menu) }
            if pad.buttonOptions?.isPressed == true { b.insert(.view) }
            if pad.buttonHome?.isPressed == true { b.insert(.nexus) }
            // The guide chord opens the quick menu instead of reaching the game.
            if b.isSuperset(of: [.view, .menu]) { b.subtract([.view, .menu]) }
            b = remapped(b)
            var left = deadzoned(SIMD2(pad.leftThumbstick.xAxis.value, pad.leftThumbstick.yAxis.value))
            var right = deadzoned(SIMD2(pad.rightThumbstick.xAxis.value, pad.rightThumbstick.yAxis.value))
            var lt = deadzoned(pad.leftTrigger.value)
            var rt = deadzoned(pad.rightTrigger.value)
            if index == 0 {
                // Player one also carries the on-screen controller, look and gyro.
                if touch.active {
                    b.formUnion(touch.buttons)
                    if simd_length(touch.left) > simd_length(left) { left = touch.left }
                    if simd_length(touch.right) > simd_length(right) { right = touch.right }
                    lt = max(lt, touch.leftTrigger)
                    rt = max(rt, touch.rightTrigger)
                    left += lookL
                    right += lookR
                }
                if let keys { merge(keys, &b, &left, &right, &lt, &rt) }
                apply(gyro, &left, &right)
            }
            engine.gamepad(index: index, buttons: b.rawValue, left: clampStick(left), right: clampStick(right),
                           leftTrigger: lt, rightTrigger: rt)
        }
    }

    /// Adds the keyboard-and-mouse controller to another (the stronger stick wins).
    private func merge(_ keys: NexusPadState, _ b: inout PadButtons, _ left: inout SIMD2<Float>,
                       _ right: inout SIMD2<Float>, _ lt: inout Float, _ rt: inout Float) {
        b.formUnion(PadButtons(rawValue: keys.buttons))
        let kl = SIMD2(keys.left_x, keys.left_y), kr = SIMD2(keys.right_x, keys.right_y)
        if simd_length(kl) > simd_length(left) { left = kl }
        if simd_length(kr) > simd_length(right) { right = kr }
        lt = max(lt, keys.left_trigger)
        rt = max(rt, keys.right_trigger)
    }

    /// Nothing pressed and the sticks and triggers near the middle.
    private func atRest(_ pad: GCExtendedGamepad) -> Bool {
        let buttons: [GCControllerButtonInput?] = [
            pad.buttonA, pad.buttonB, pad.buttonX, pad.buttonY, pad.leftShoulder, pad.rightShoulder,
            pad.buttonMenu, pad.buttonOptions, pad.buttonHome, pad.leftThumbstickButton, pad.rightThumbstickButton,
            pad.dpad.up, pad.dpad.down, pad.dpad.left, pad.dpad.right,
        ]
        if buttons.contains(where: { $0?.isPressed == true }) { return false }
        let sticks = [pad.leftThumbstick, pad.rightThumbstick]
        if sticks.contains(where: { simd_length(SIMD2($0.xAxis.value, $0.yAxis.value)) > 0.3 }) { return false }
        return pad.leftTrigger.value < 0.1 && pad.rightTrigger.value < 0.1
    }

    /// Radial dead zone, rescaled so the edge is still full deflection.
    private func deadzoned(_ v: SIMD2<Float>) -> SIMD2<Float> {
        let dz = tuning.stickDeadzone
        guard dz > 0 else { return v }
        let length = simd_length(v)
        guard length > dz else { return .zero }
        return v / length * min(1, (length - dz) / (1 - dz))
    }

    private func deadzoned(_ t: Float) -> Float {
        let dz = tuning.triggerDeadzone
        guard dz > 0 else { return t }
        return t <= dz ? 0 : min(1, (t - dz) / (1 - dz))
    }

    private func clampStick(_ v: SIMD2<Float>) -> SIMD2<Float> {
        simd_length(v) > 1 ? simd_normalize(v) : v
    }

    private struct GyroSample {
        var output = "rightJoystick"
        var value = SIMD2<Float>.zero
    }

    private func apply(_ gyro: GyroSample?, _ left: inout SIMD2<Float>, _ right: inout SIMD2<Float>) {
        guard let gyro else { return }
        if gyro.output == "leftJoystick" { left += gyro.value } else { right += gyro.value }
    }

    /// Straight-ahead for tilt steering: the screen's "up" when steering began.
    private var steerNeutral: SIMD2<Double>?
    /// Smoothed gyro output (removes sensor jitter at rest).
    private var gyroSmoothed = SIMD2<Float>.zero

    /// Makes the phone's current position the centre for tilt steering.
    func recenterGyro() { steerNeutral = nil }

    /// Reads the gyroscope when the layout or the gyro setting wants it.
    ///
    /// Everything is worked out from gravity, so it doesn't matter which way round the
    /// phone is or how far back it's tilted: turning is measured around the real
    /// vertical, and steering is the phone's roll from where it was when steering began.
    private func gyroOutput(aiming: Bool) -> GyroSample? {
        var spec: GyroSpec?
        if touch.active, let g = touch.layoutGyro { spec = g }
        switch tuning.gyroMode {
        case .off: break
        case .aim: spec = spec ?? GyroSpec()
        case .aimWhileAiming: if aiming { spec = spec ?? GyroSpec() }
        case .steer: spec = GyroSpec(output: "leftJoystick", sensitivity: 1, horizontalOnly: true)
        }
        let now = CACurrentMediaTime()
        guard let spec, motion.isDeviceMotionAvailable else {
            // Keep the sensor warm briefly so aim-while-holding starts instantly.
            if motion.isDeviceMotionActive, now - gyroIdleSince > 3 {
                motion.stopDeviceMotionUpdates()
                steerNeutral = nil
            }
            gyroSmoothed = .zero
            return nil
        }
        gyroIdleSince = now
        if !motion.isDeviceMotionActive {
            motion.deviceMotionUpdateInterval = 1.0 / 120
            motion.startDeviceMotionUpdates()
        }
        guard let m = motion.deviceMotion else { return nil }
        let g = SIMD3(m.gravity.x, m.gravity.y, m.gravity.z)
        // World "up" as seen in the screen's plane (device x/y), and the screen's
        // right-hand direction derived from it.
        let planar = SIMD2(-g.x, -g.y)
        let planarLength = simd_length(planar)

        if spec.horizontalOnly {
            guard planarLength > 0.2 else { return GyroSample(output: spec.output, value: .zero) } // lying flat
            let up = planar / planarLength
            if steerNeutral == nil { steerNeutral = up }
            let n = steerNeutral!
            // Turning the phone clockwise (like a wheel to the right) turns world-up
            // anticlockwise in the phone's frame: a positive angle from the centre.
            let angle = atan2(n.x * up.y - n.y * up.x, simd_dot(n, up))
            let lock = 35 * Double.pi / 180 / max(tuning.gyroSensitivity > 0 ? Double(tuning.gyroSensitivity) : 1, 0.3)
            let x = Float(max(-1, min(1, angle / lock)))
            return GyroSample(output: spec.output, value: [x, 0])
        }
        steerNeutral = nil

        let r = SIMD3(m.rotationRate.x, m.rotationRate.y, m.rotationRate.z)
        let gLength = max(simd_length(g), 0.001)
        // Turning right is a clockwise (negative) turn about world-up, i.e. -gravity.
        var x = simd_dot(r, g / gLength)
        // Tipping the top edge away (looking up) is a negative turn about the screen's
        // right axis. Lying flat, fall back to the interface orientation.
        let rightAxis: SIMD3<Double>
        if planarLength > 0.2 {
            let up = planar / planarLength
            rightAxis = [up.y, -up.x, 0]
        } else {
            rightAxis = switch appOrientation {
            case .landscapeRight: [0, -1, 0]
            case .landscapeLeft: [0, 1, 0]
            case .portraitUpsideDown: [-1, 0, 0]
            default: [1, 0, 0]
            }
        }
        var y = -simd_dot(r, rightAxis)
        let noise = 0.015
        x = abs(x) < noise ? 0 : x
        y = abs(y) < noise ? 0 : y
        if tuning.invertGyroY { y = -y }
        if tuning.invertGyroX { x = -x }
        let k = Float(0.45) * Float(spec.sensitivity) * tuning.gyroSensitivity
        var v = SIMD2<Float>(Float(x) * k, Float(y) * k)
        // Games ignore small stick movements (their dead zone), which would swallow
        // slow turns: start any non-zero movement just past it.
        let length = simd_length(v)
        if length > 0.001 {
            let deadzone: Float = 0.12
            v = v / length * min(1, deadzone + length * (1 - deadzone))
        }
        gyroSmoothed = gyroSmoothed * 0.35 + v * 0.65
        return GyroSample(output: spec.output, value: gyroSmoothed)
    }

    /// The app window's orientation (not an external display's).
    private var appOrientation: UIInterfaceOrientation {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.session.role == .windowApplication }?
            .effectiveGeometry.interfaceOrientation ?? .landscapeRight
    }
}

/// CADisplayLink retains its target; this keeps the input object itself un-retained.
private final class DisplayTarget: NSObject {
    weak var owner: ControllerInput?
    init(_ owner: ControllerInput) { self.owner = owner }
    @objc func tick() {
        MainActor.assumeIsolated { owner?.sample() }
    }
}
