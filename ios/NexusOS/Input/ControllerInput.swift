// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import GameController
import UIKit

/// Game controllers (Xbox, DualSense, MFi and clip-on phone controllers such as
/// Backbone or Kishi). Sampled once per display refresh while streaming — up to 120 Hz
/// on ProMotion iPhones and iPads — and sent to the engine.
@MainActor
final class ControllerInput: ObservableObject {
    @Published private(set) var names: [String] = []
    weak var engine: NexusEngine?

    private var link: CADisplayLink?
    private var observers: [NSObjectProtocol] = []

    init() {
        let center = NotificationCenter.default
        for name in [Notification.Name.GCControllerDidConnect, .GCControllerDidDisconnect] {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.refresh() }
            })
        }
        refresh()
    }

    var hasController: Bool { !names.isEmpty }

    func refresh() {
        let pads = GCController.controllers().filter { $0.extendedGamepad != nil }
        names = pads.map { $0.vendorName ?? "Controller" }
        if link != nil { claimSystemButtons() }
    }

    func start() {
        guard link == nil else { return }
        claimSystemButtons()
        let link = CADisplayLink(target: DisplayTarget(self), selector: #selector(DisplayTarget.tick))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    func stop() {
        link?.invalidate()
        link = nil
        for pad in GCController.controllers() {
            pad.extendedGamepad?.buttonHome?.preferredSystemGestureState = .enabled
            pad.extendedGamepad?.buttonMenu.preferredSystemGestureState = .enabled
        }
    }

    /// While streaming, the Home (Xbox) and Menu buttons go to the game, not iOS.
    private func claimSystemButtons() {
        for pad in GCController.controllers() {
            pad.extendedGamepad?.buttonHome?.preferredSystemGestureState = .alwaysReceive
            pad.extendedGamepad?.buttonMenu.preferredSystemGestureState = .alwaysReceive
        }
    }

    fileprivate func sample() {
        guard let engine else { return }
        let pads = GCController.controllers().compactMap(\.extendedGamepad)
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
            engine.gamepad(
                index: index,
                buttons: b.rawValue,
                left: SIMD2(pad.leftThumbstick.xAxis.value, pad.leftThumbstick.yAxis.value),
                right: SIMD2(pad.rightThumbstick.xAxis.value, pad.rightThumbstick.yAxis.value),
                leftTrigger: pad.leftTrigger.value,
                rightTrigger: pad.rightTrigger.value)
        }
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
