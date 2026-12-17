// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import Foundation
import NexusCore

/// Swift face of the Rust engine (`NexusCore.h`). Commands are JSON; events arrive as
/// dictionaries on an arbitrary thread through `onEvent`.
final class NexusEngine {
    private var core: OpaquePointer?
    private let onEvent: ([String: Any]) -> Void
    private let video: H264Renderer

    static var version: String { String(cString: nexus_core_version()) }

    init(video: H264Renderer, onEvent: @escaping ([String: Any]) -> Void) {
        self.video = video
        self.onEvent = onEvent

        var callbacks = NexusCallbacks(
            context: Unmanaged.passUnretained(self).toOpaque(),
            on_event: { context, json in
                guard let context, let json else { return }
                let engine = Unmanaged<NexusEngine>.fromOpaque(context).takeUnretainedValue()
                let data = Data(bytes: json, count: strlen(json))
                if let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
                    engine.onEvent(object)
                }
            },
            on_video: { context, bytes, length in
                guard let context, let bytes, length > 0 else { return }
                let engine = Unmanaged<NexusEngine>.fromOpaque(context).takeUnretainedValue()
                engine.video.enqueue(Data(bytes: bytes, count: length))
            },
            keychain_read: { _, key in
                guard let key, let value = Keychain.read(String(cString: key)) else { return nil }
                return strdup(value)
            },
            keychain_write: { _, key, value in
                guard let key, let value else { return false }
                return Keychain.write(String(cString: key), value: String(cString: value))
            },
            keychain_remove: { _, key in
                guard let key else { return false }
                return Keychain.remove(String(cString: key))
            }
        )
        let locale = Locale.current.identifier.replacingOccurrences(of: "_", with: "-")
        let logURL = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("engine.log")
        let settings: [String: Any] = ["locale": locale, "logPath": logURL.path]
        let config = (try? JSONSerialization.data(withJSONObject: settings))
            .flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
        core = nexus_core_new(config, &callbacks)
    }

    deinit {
        if let core { nexus_core_free(core) }
    }

    var isRunning: Bool { core != nil }

    func send(_ command: [String: Any]) {
        guard let core,
              let data = try? JSONSerialization.data(withJSONObject: command),
              let text = String(data: data, encoding: .utf8) else { return }
        nexus_core_command(core, text)
    }

    func gamepad(index: Int, buttons: UInt16, left: SIMD2<Float>, right: SIMD2<Float>,
                 leftTrigger: Float, rightTrigger: Float) {
        guard let core else { return }
        nexus_core_gamepad(core, UInt8(clamping: index), buttons,
                           left.x, left.y, right.x, right.y, leftTrigger, rightTrigger)
    }

    /// A key for cloud games that take a real keyboard (Windows virtual-key code).
    func keyboard(vkey: UInt8, pressed: Bool) {
        guard let core, vkey != 0 else { return }
        nexus_core_keyboard(core, vkey, pressed)
    }

    /// Mouse movement (x right, y down), wheel (+120 a notch up) and buttons
    /// (1 left, 2 right, 4 middle, 8 back, 16 forward) for cloud games that take a mouse.
    func mouse(dx: Int32, dy: Int32, wheel: Int32, buttons: UInt8) {
        guard let core else { return }
        nexus_core_mouse(core, dx, dy, wheel, buttons)
    }
}

/// Button bits of the xCloud input protocol (mirrors `NexusCore.h`).
struct PadButtons: OptionSet {
    let rawValue: UInt16
    static let nexus = PadButtons(rawValue: 1 << 1)
    static let menu = PadButtons(rawValue: 1 << 2)
    static let view = PadButtons(rawValue: 1 << 3)
    static let a = PadButtons(rawValue: 1 << 4)
    static let b = PadButtons(rawValue: 1 << 5)
    static let x = PadButtons(rawValue: 1 << 6)
    static let y = PadButtons(rawValue: 1 << 7)
    static let dpadUp = PadButtons(rawValue: 1 << 8)
    static let dpadDown = PadButtons(rawValue: 1 << 9)
    static let dpadLeft = PadButtons(rawValue: 1 << 10)
    static let dpadRight = PadButtons(rawValue: 1 << 11)
    static let leftShoulder = PadButtons(rawValue: 1 << 12)
    static let rightShoulder = PadButtons(rawValue: 1 << 13)
    static let leftThumb = PadButtons(rawValue: 1 << 14)
    static let rightThumb = PadButtons(rawValue: 1 << 15)
}
