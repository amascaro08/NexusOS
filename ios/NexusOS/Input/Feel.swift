// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import AVFoundation
import CoreHaptics
import GameController
import UIKit

/// Interface sounds and controller haptics for the menus: a soft click as focus moves,
/// a fuller one on select, a lower one on back, and a short chime when NexusOS opens.
///
/// The sounds are synthesised once at launch (no audio files) and kept quiet. Outside a
/// game they play in the "ambient" audio category, so they follow the silent switch and
/// mix with your music. A press of A also gives the controller a short, light rumble.
@MainActor
final class Feel {
    static let shared = Feel()

    enum Sound: CaseIterable {
        case focus, select, back, tab, chime
    }

    private let engine = AVAudioEngine()
    private let format = AVAudioFormat(standardFormatWithSampleRate: 44_100, channels: 1)!
    private var players: [AVAudioPlayerNode] = []
    private var nextPlayer = 0
    private var buffers: [Sound: AVAudioPCMBuffer] = [:]
    private var idleTask: Task<Void, Never>?
    private var lastFocus: CFTimeInterval = 0
    private var padEngines: [ObjectIdentifier: CHHapticEngine] = [:]
    private var padPlayers: [ObjectIdentifier: CHHapticAdvancedPatternPlayer] = [:]
    private var chimed = false
    private var observers: [NSObjectProtocol] = []

    private init() {
        for _ in 0..<4 {
            let p = AVAudioPlayerNode()
            engine.attach(p)
            engine.connect(p, to: engine.mainMixerNode, format: format)
            players.append(p)
        }
        engine.mainMixerNode.outputVolume = 0.9
        for sound in Sound.allCases { buffers[sound] = Self.render(sound, format: format) }
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: .GCControllerDidDisconnect, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.releaseControllers() }
        })
        observers.append(center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil,
                                            queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.sleep() }
        })
    }

    // MARK: What the app calls

    private var prefs: StreamPrefs? { AppModel.shared?.prefs }
    /// A game owns the audio and the controller while it streams.
    private var inGame: Bool { AppModel.shared?.streaming != nil }
    private var soundsOn: Bool { !Demo.on && !inGame && prefs?.interfaceSounds != false }
    private var hapticsOn: Bool { !inGame && prefs?.hapticFeedback != false }

    /// Focus moved to another item.
    func focusMoved() {
        let now = CACurrentMediaTime()
        // Held stick: keep the clicks from blurring into a buzz.
        guard now - lastFocus > 0.045 else { return }
        lastFocus = now
        play(.focus)
    }

    /// A was pressed on something (or a button was tapped).
    func select(rumble: Bool = true) {
        play(.select)
        if rumble { pulseControllers(intensity: 0.55, duration: 0.045) }
    }

    /// B went back or closed something.
    func back() {
        play(.back)
        pulseControllers(intensity: 0.3, duration: 0.03)
    }

    /// Another tab (LB/RB, the tab bar, the Xbox button home).
    func tab() { play(.tab) }

    /// The chime, once each time the app starts.
    func startup() {
        guard !chimed else { return }
        chimed = true
        guard prefs?.startupSound != false else { return }
        play(.chime)
    }

    /// A game is taking over the controller (its own rumble) and the audio.
    func gameStarting() {
        releaseControllers()
        sleep()
    }

    // MARK: Sound

    private func play(_ sound: Sound) {
        guard soundsOn, let buffer = buffers[sound] else { return }
        guard wake() else { return }
        let player = players[nextPlayer]
        nextPlayer = (nextPlayer + 1) % players.count
        player.scheduleBuffer(buffer, at: nil, options: .interrupts)
        if !player.isPlaying { player.play() }
        scheduleSleep(after: sound == .chime ? 4 : 8)
    }

    /// Starts the audio engine if needed. Outside a game, in the ambient category.
    private func wake() -> Bool {
        if engine.isRunning { return true }
        let session = AVAudioSession.sharedInstance()
        if AppModel.shared?.streaming == nil, session.category != .ambient {
            try? session.setCategory(.ambient, mode: .default, options: [])
        }
        try? session.setActive(true)
        engine.prepare()
        do {
            try engine.start()
            return true
        } catch {
            return false
        }
    }

    private func scheduleSleep(after seconds: Double) {
        idleTask?.cancel()
        idleTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            guard !Task.isCancelled else { return }
            self?.sleep()
        }
    }

    private func sleep() {
        idleTask?.cancel()
        idleTask = nil
        guard engine.isRunning else { return }
        players.forEach { $0.stop() }
        engine.stop()
    }

    // MARK: Controller haptics

    private func pulseControllers(intensity: Float, duration: TimeInterval) {
        guard hapticsOn else { return }
        for pad in GCController.controllers() where pad.extendedGamepad != nil {
            let key = ObjectIdentifier(pad)
            guard let engine = padEngine(pad, key: key) else { continue }
            let event = CHHapticEvent(eventType: .hapticContinuous, parameters: [
                CHHapticEventParameter(parameterID: .hapticIntensity, value: intensity),
                CHHapticEventParameter(parameterID: .hapticSharpness, value: 0.6),
            ], relativeTime: 0, duration: duration)
            guard let pattern = try? CHHapticPattern(events: [event], parameters: []),
                  let player = try? engine.makeAdvancedPlayer(with: pattern) else { continue }
            try? padPlayers[key]?.stop(atTime: CHHapticTimeImmediate)
            try? engine.start()
            try? player.start(atTime: CHHapticTimeImmediate)
            padPlayers[key] = player
        }
    }

    private func padEngine(_ pad: GCController, key: ObjectIdentifier) -> CHHapticEngine? {
        if let e = padEngines[key] { return e }
        guard let e = pad.haptics?.createEngine(withLocality: .default) else { return nil }
        e.isAutoShutdownEnabled = true
        try? e.start()
        padEngines[key] = e
        return e
    }

    private func releaseControllers() {
        for p in padPlayers.values { try? p.stop(atTime: CHHapticTimeImmediate) }
        padPlayers = [:]
        padEngines.values.forEach { $0.stop() }
        padEngines = [:]
    }

    // MARK: Synthesis

    /// One partial of a sound: a sine that starts at `start`, rises in `attack` seconds
    /// and fades with time constant `decay`, optionally gliding to `toFrequency`.
    private struct Partial {
        var frequency: Double
        var toFrequency: Double? = nil
        var amplitude: Double
        var start = 0.0
        var attack = 0.002
        var decay: Double
    }

    private static func render(_ sound: Sound, format: AVAudioFormat) -> AVAudioPCMBuffer? {
        let spec: (Double, Float, [Partial]) = switch sound {
        case .focus:
            // A soft, high tick.
            (0.05, 0.11, [Partial(frequency: 2_350, amplitude: 1, attack: 0.0008, decay: 0.007),
                          Partial(frequency: 3_520, amplitude: 0.35, attack: 0.0008, decay: 0.004)])
        case .select:
            // A rounder "tock" a fifth apart, with a little lift.
            (0.16, 0.2, [Partial(frequency: 880, toFrequency: 940, amplitude: 1, decay: 0.04),
                         Partial(frequency: 1_320, toFrequency: 1_410, amplitude: 0.55, decay: 0.03),
                         Partial(frequency: 2_640, amplitude: 0.12, decay: 0.012)])
        case .back:
            // The same, falling.
            (0.15, 0.17, [Partial(frequency: 700, toFrequency: 560, amplitude: 1, decay: 0.035),
                          Partial(frequency: 1_050, toFrequency: 840, amplitude: 0.4, decay: 0.025)])
        case .tab:
            (0.11, 0.14, [Partial(frequency: 1_318, amplitude: 1, decay: 0.022),
                          Partial(frequency: 1_975, amplitude: 0.45, decay: 0.016)])
        case .chime:
            // A rising C major arpeggio of soft bells over a warm low note.
            (2.0, 0.32, [
                Partial(frequency: 261.6, amplitude: 0.35, attack: 0.25, decay: 0.7),
                Partial(frequency: 523.25, amplitude: 1, start: 0, attack: 0.004, decay: 0.55),
                Partial(frequency: 523.25 * 2.76, amplitude: 0.18, start: 0, attack: 0.002, decay: 0.12),
                Partial(frequency: 659.25, amplitude: 0.9, start: 0.09, attack: 0.004, decay: 0.55),
                Partial(frequency: 659.25 * 2.76, amplitude: 0.15, start: 0.09, attack: 0.002, decay: 0.12),
                Partial(frequency: 783.99, amplitude: 0.85, start: 0.18, attack: 0.004, decay: 0.6),
                Partial(frequency: 783.99 * 2.76, amplitude: 0.13, start: 0.18, attack: 0.002, decay: 0.12),
                Partial(frequency: 1_046.5, amplitude: 0.8, start: 0.3, attack: 0.004, decay: 0.75),
                Partial(frequency: 1_046.5 * 2, amplitude: 0.12, start: 0.3, attack: 0.004, decay: 0.3),
            ])
        }
        let (length, peak, partials) = spec
        let rate = format.sampleRate
        let frames = AVAudioFrameCount(length * rate)
        guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames),
              let out = buffer.floatChannelData?[0] else { return nil }
        buffer.frameLength = frames
        var samples = [Double](repeating: 0, count: Int(frames))
        for p in partials {
            var phase = 0.0
            let first = Int(p.start * rate)
            guard first < samples.count else { continue }
            for i in first..<samples.count {
                let t = Double(i - first) / rate
                let f = p.toFrequency.map { p.frequency + ($0 - p.frequency) * min(1, t / 0.06) } ?? p.frequency
                phase += 2 * .pi * f / rate
                let envelope = min(1, t / p.attack) * exp(-t / p.decay)
                samples[i] += sin(phase) * p.amplitude * envelope
            }
        }
        // Fade the last few milliseconds so nothing clicks at the end.
        let tail = min(samples.count, Int(0.004 * rate))
        for k in 0..<tail { samples[samples.count - 1 - k] *= Double(k) / Double(tail) }
        let top = samples.map(abs).max() ?? 1
        let scale = top > 0 ? Double(peak) / top : 0
        for i in 0..<samples.count { out[i] = Float(samples[i] * scale) }
        return buffer
    }
}
