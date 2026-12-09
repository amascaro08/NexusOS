// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import CoreHaptics
import GameController

/// The game's rumble: on the controller that has motors (Xbox, DualSense, Backbone…),
/// or on the phone itself when playing with touch.
@MainActor
final class Rumble {
    private var engines: [ObjectIdentifier: CHHapticEngine] = [:]
    private var players: [ObjectIdentifier: CHHapticAdvancedPatternPlayer] = [:]
    private var phone: CHHapticEngine?
    private var phonePlayer: CHHapticAdvancedPatternPlayer?

    var controllers = true
    var phoneFallback = true

    func play(_ event: [String: Any]) {
        let num = { (k: String) in Float(event[k] as? Double ?? Double(event[k] as? Int ?? 0)) }
        let index = event["index"] as? Int ?? 0
        let strong = max(num("left"), num("right"), num("leftTrigger") * 0.6, num("rightTrigger") * 0.6)
        let duration = Double(event["durationMs"] as? Int ?? 0) / 1000
        let sharpness = num("right") > num("left") ? 0.55 : 0.25
        let pads = GCController.controllers().filter { $0.extendedGamepad != nil }

        if pads.indices.contains(index), controllers {
            let pad = pads[index]
            if let engine = engine(for: pad) {
                run(on: engine, key: ObjectIdentifier(pad), intensity: strong, sharpness: Float(sharpness), duration: duration)
            }
        } else if pads.isEmpty, phoneFallback, CHHapticEngine.capabilitiesForHardware().supportsHaptics {
            if phone == nil {
                phone = try? CHHapticEngine()
                phone?.isAutoShutdownEnabled = true
                try? phone?.start()
            }
            if let phone {
                // The phone's motor is small: lift soft rumbles so they're felt.
                run(on: phone, key: nil, intensity: strong > 0 ? min(1, 0.25 + strong * 0.75) : 0,
                    sharpness: Float(sharpness), duration: duration)
            }
        }
    }

    func stopAll() {
        for p in players.values { try? p.stop(atTime: CHHapticTimeImmediate) }
        try? phonePlayer?.stop(atTime: CHHapticTimeImmediate)
        players = [:]
        phonePlayer = nil
        engines.values.forEach { $0.stop() }
        engines = [:]
        phone?.stop()
        phone = nil
    }

    private func engine(for pad: GCController) -> CHHapticEngine? {
        let key = ObjectIdentifier(pad)
        if let e = engines[key] { return e }
        guard let e = pad.haptics?.createEngine(withLocality: .default) else { return nil }
        try? e.start()
        engines[key] = e
        return e
    }

    private func run(on engine: CHHapticEngine, key: ObjectIdentifier?, intensity: Float,
                     sharpness: Float, duration: TimeInterval) {
        let old = key.flatMap { players[$0] } ?? (key == nil ? phonePlayer : nil)
        try? old?.stop(atTime: CHHapticTimeImmediate)
        guard intensity > 0.01, duration > 0 else { return }
        let event = CHHapticEvent(eventType: .hapticContinuous, parameters: [
            CHHapticEventParameter(parameterID: .hapticIntensity, value: intensity),
            CHHapticEventParameter(parameterID: .hapticSharpness, value: sharpness),
        ], relativeTime: 0, duration: min(duration, 5))
        guard let pattern = try? CHHapticPattern(events: [event], parameters: []),
              let player = try? engine.makeAdvancedPlayer(with: pattern) else { return }
        try? engine.start()
        try? player.start(atTime: CHHapticTimeImmediate)
        if let key { players[key] = player } else { phonePlayer = player }
    }
}
