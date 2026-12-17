// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import Foundation
import GameController
import NexusCore
import ObjectiveC
import UIKit

/// How a keyboard and mouse play (same choices as the Linux app).
enum KeyboardMouseMode: String, Codable, CaseIterable, Identifiable {
    /// Cloud games built for a mouse and keyboard get them; everything else gets the
    /// keys as a controller.
    case auto
    /// The keys and mouse always act as a controller.
    case controller
    /// The keyboard and mouse don't reach games.
    case off

    var id: String { rawValue }
    var label: String {
        switch self {
        case .auto: "Auto"
        case .controller: "Always as a controller"
        case .off: "Off"
        }
    }
    var detail: String {
        switch self {
        case .auto: "Cloud games made for a mouse and keyboard get them. Other games, and Remote Play, get the keys as a controller."
        case .controller: "Every game gets a controller: WASD moves, the mouse looks, clicks are the triggers."
        case .off: "The keyboard and mouse only work the menus."
        }
    }
}

/// One row of the key map, for Settings.
struct KeyAction: Identifiable, Equatable {
    let id: String
    let label: String
    let keys: [String]
}

/// Keyboard and mouse play on the iPad (and iPhone). Keys and buttons come from
/// GameController; the Rust engine turns them into a controller (`NexusMkb`, the same
/// key map as the Linux app) or, for cloud games made for them, sends them as they are.
@MainActor
final class KeyboardMouseInput: ObservableObject {
    /// Keys that open the quick menu while playing and go home in the menus. iPad
    /// keyboards have no F1 or Esc, so the ` key next to 1 does it too.
    static let guideKeys: Set<String> = ["F1", "Backtick"]
    /// How long Settings waits for a key.
    static let rebindSeconds: TimeInterval = 6

    @Published private(set) var keyboardConnected = false
    @Published private(set) var mouseConnected = false
    /// The keyboard or mouse played this stream (touch controls step aside).
    @Published private(set) var usedThisStream = false
    /// The key-map action waiting for a key in Settings.
    @Published private(set) var listening: String?
    /// A key was bound in Settings: the new saved key map.
    var onKeyMapChanged: (([String: String]) -> Void)?
    /// The guide key, while a game is on screen.
    var onGuide: (() -> Void)?
    weak var engine: NexusEngine?

    private let mkb = nexus_mkb_new()
    private var mode = KeyboardMouseMode.auto
    private var target: StreamTarget?
    /// The game takes the real keyboard and mouse.
    private var native = false
    /// Keys and the mouse go to the game right now.
    private var capturing = false
    private var observers: [NSObjectProtocol] = []
    private var listenTask: Task<Void, Never>?
    // Native mouse, gathered between display refreshes.
    private var moveX: Float = 0
    private var moveY: Float = 0
    private var wheelNotches: Int32 = 0
    private var buttons: UInt8 = 0
    private var buttonsSent: UInt8 = 0
    private var heldKeys: Set<UInt8> = []
    // Scroll wheels and trackpads report different amounts: one notch at a time.
    private var scrollAccum: Float = 0
    private var lastNotch: CFTimeInterval = 0

    init() {
        let center = NotificationCenter.default
        for name in [Notification.Name.GCKeyboardDidConnect, .GCKeyboardDidDisconnect,
                     .GCMouseDidConnect, .GCMouseDidDisconnect] {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.refresh() }
            })
        }
        refresh()
    }

    deinit {
        if let mkb { nexus_mkb_free(mkb) }
    }

    // MARK: Devices

    private func refresh() {
        let keyboard = GCKeyboard.coalesced
        keyboard?.handlerQueue = .main
        keyboard?.keyboardInput?.keyChangedHandler = { [weak self] _, _, code, pressed in
            MainActor.assumeIsolated { self?.key(code, pressed: pressed) }
        }
        for mouse in GCMouse.mice() { watch(mouse) }
        let hasKeyboard = keyboard != nil
        let hasMouse = !GCMouse.mice().isEmpty
        if hasKeyboard != keyboardConnected { keyboardConnected = hasKeyboard }
        if hasMouse != mouseConnected { mouseConnected = hasMouse }
        updatePointerLock()
    }

    private func watch(_ mouse: GCMouse) {
        mouse.handlerQueue = .main
        guard let input = mouse.mouseInput else { return }
        input.mouseMovedHandler = { [weak self] _, dx, dy in
            // GameController's y points up; games and the key map want it pointing down.
            MainActor.assumeIsolated { self?.moved(dx, -dy) }
        }
        input.leftButton.pressedChangedHandler = { [weak self] _, _, pressed in
            MainActor.assumeIsolated { self?.button("MouseLeft", bit: 1, pressed: pressed) }
        }
        input.rightButton?.pressedChangedHandler = { [weak self] _, _, pressed in
            MainActor.assumeIsolated { self?.button("MouseRight", bit: 2, pressed: pressed) }
        }
        input.middleButton?.pressedChangedHandler = { [weak self] _, _, pressed in
            MainActor.assumeIsolated { self?.button("MouseMiddle", bit: 4, pressed: pressed) }
        }
        let extra = input.auxiliaryButtons ?? []
        if extra.count > 0 {
            extra[0].pressedChangedHandler = { [weak self] _, _, pressed in
                MainActor.assumeIsolated { self?.button("MouseBack", bit: 8, pressed: pressed) }
            }
        }
        if extra.count > 1 {
            extra[1].pressedChangedHandler = { [weak self] _, _, pressed in
                MainActor.assumeIsolated { self?.button("MouseForward", bit: 16, pressed: pressed) }
            }
        }
        input.scroll.valueChangedHandler = { [weak self] _, _, y in
            MainActor.assumeIsolated { self?.scrolled(y) }
        }
    }

    // MARK: Settings

    func configure(mode: KeyboardMouseMode, sensitivity: Double, invertY: Bool, keyMap: [String: String]) {
        let config: [String: Any] = ["sensitivity": sensitivity, "invertY": invertY, "keyMap": keyMap]
        if let mkb, let data = try? JSONSerialization.data(withJSONObject: config),
           let text = String(data: data, encoding: .utf8) {
            nexus_mkb_configure(mkb, text)
        }
        if mode != self.mode {
            self.mode = mode
            chooseNative()
        }
    }

    /// The key map as Settings shows it.
    func describe() -> (actions: [KeyAction], keyMap: [String: String], isDefault: Bool) {
        guard let mkb, let raw = nexus_mkb_describe(mkb) else { return ([], [:], true) }
        defer { nexus_string_free(raw) }
        let data = Data(bytes: raw, count: strlen(raw))
        guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return ([], [:], true)
        }
        let actions = (object["actions"] as? [[String: Any]] ?? []).compactMap { a -> KeyAction? in
            guard let id = a["id"] as? String, let label = a["label"] as? String else { return nil }
            return KeyAction(id: id, label: label, keys: a["keys"] as? [String] ?? [])
        }
        return (actions, object["keyMap"] as? [String: String] ?? [:], object["isDefault"] as? Bool ?? true)
    }

    /// Waits for the next key or mouse button for `action` (Settings).
    func listen(for action: String) {
        listening = action
        listenTask?.cancel()
        listenTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(Self.rebindSeconds))
            if !Task.isCancelled { self?.cancelListening() }
        }
    }

    func cancelListening() {
        listenTask?.cancel()
        listenTask = nil
        listening = nil
    }

    func resetKeys() {
        guard let mkb else { return }
        nexus_mkb_reset_keys(mkb)
        onKeyMapChanged?(describe().keyMap)
    }

    private func bind(_ name: String, to action: String) {
        cancelListening()
        // The guide keys stay the guide; pressing one just cancels.
        guard let mkb, !Self.guideKeys.contains(name), nexus_mkb_rebind(mkb, action, name) else { return }
        Feel.shared.select()
        onKeyMapChanged?(describe().keyMap)
    }

    // MARK: Streams

    func begin(_ target: StreamTarget) {
        self.target = target
        usedThisStream = false
        chooseNative()
    }

    func end() {
        releaseEverything()
        target = nil
        native = false
        capturing = false
        usedThisStream = false
        updatePointerLock()
    }

    /// Cloud games that list mouse and keyboard get them as they are (in Auto).
    private func chooseNative() {
        let wanted: Bool
        if mode == .auto, case .game(let game)? = target {
            wanted = game.inputs.contains { $0.caseInsensitiveCompare("MKB") == .orderedSame }
        } else {
            wanted = false
        }
        guard wanted != native else { return }
        releaseEverything()
        native = wanted
    }

    /// Once a display refresh while streaming: the keys as a controller for player one
    /// (nil when the keys aren't playing as a controller right now).
    func frame(now: CFTimeInterval) -> NexusPadState? {
        let capture = target != nil && mode != .off && PadNavigator.shared.gameOwnsController
        if capture != capturing {
            capturing = capture
            updatePointerLock()
            if !capture {
                releaseEverything()
                // One resting frame so nothing stays held in the game.
                return native ? nil : NexusPadState()
            }
        }
        guard capture, let mkb else { return nil }
        if native {
            flushMouse()
            return nil
        }
        var state = NexusPadState()
        _ = nexus_mkb_sample(mkb, now, &state)
        return state
    }

    private func flushMouse() {
        let dx = Int32(moveX.rounded(.towardZero)), dy = Int32(moveY.rounded(.towardZero))
        guard dx != 0 || dy != 0 || wheelNotches != 0 || buttons != buttonsSent else { return }
        moveX -= Float(dx)
        moveY -= Float(dy)
        engine?.mouse(dx: dx, dy: dy, wheel: wheelNotches * 120, buttons: buttons)
        wheelNotches = 0
        buttonsSent = buttons
    }

    private func releaseEverything() {
        if let mkb { nexus_mkb_release_all(mkb) }
        for vk in heldKeys { engine?.keyboard(vkey: vk, pressed: false) }
        heldKeys.removeAll()
        if buttonsSent != 0 { engine?.mouse(dx: 0, dy: 0, wheel: 0, buttons: 0) }
        buttons = 0
        buttonsSent = 0
        moveX = 0
        moveY = 0
        wheelNotches = 0
    }

    // MARK: Events

    private func key(_ code: GCKeyCode, pressed: Bool) {
        guard let raw = nexus_key_name_for_hid(UInt16(truncatingIfNeeded: code.rawValue)) else { return }
        let name = String(cString: raw)
        if let action = listening {
            if pressed { bind(name, to: action) }
            return
        }
        if Self.guideKeys.contains(name) {
            if pressed, target != nil, AppModel.shared?.minimized == false { onGuide?() }
            return
        }
        guard capturing else { return }
        if native {
            let vk = nexus_key_vk(name)
            guard vk != 0 else { return }
            if pressed { heldKeys.insert(vk) } else { heldKeys.remove(vk) }
            engine?.keyboard(vkey: vk, pressed: pressed)
            if pressed { markUsed() }
        } else if let mkb, nexus_mkb_key(mkb, name, pressed), pressed {
            markUsed()
        }
    }

    private func button(_ name: String, bit: UInt8, pressed: Bool) {
        if let action = listening {
            if pressed { bind(name, to: action) }
            return
        }
        guard capturing else { return }
        if pressed { markUsed() }
        if native {
            if pressed { buttons |= bit } else { buttons &= ~bit }
            flushMouse()
        } else if let mkb {
            _ = nexus_mkb_key(mkb, name, pressed)
        }
    }

    private func moved(_ dx: Float, _ dy: Float) {
        guard capturing, listening == nil else { return }
        if native {
            moveX += dx
            moveY += dy
        } else if let mkb {
            nexus_mkb_motion(mkb, dx, dy)
        }
    }

    private func scrolled(_ y: Float) {
        let now = CACurrentMediaTime()
        scrollAccum += y
        guard abs(scrollAccum) >= 1, now - lastNotch > 0.06 else { return }
        let up = scrollAccum > 0
        scrollAccum = 0
        lastNotch = now
        if let action = listening {
            bind(up ? "WheelUp" : "WheelDown", to: action)
            return
        }
        guard capturing else { return }
        markUsed()
        if native {
            wheelNotches += up ? 1 : -1
        } else if let mkb {
            nexus_mkb_wheel(mkb, up ? 1 : -1, now)
        }
    }

    private func markUsed() {
        if !usedThisStream { usedThisStream = true }
    }

    // MARK: Pointer lock

    /// Hides the pointer and keeps it in the game while the mouse plays.
    private func updatePointerLock() {
        PointerLock.shared.wanted = capturing && mouseConnected
    }
}

/// iPadOS locks the pointer when the window's root view controller asks for it. The
/// app's root is SwiftUI's hosting controller, so its `prefersPointerLocked` is
/// answered at runtime. iPadOS only honours it while the app fills the screen.
@MainActor
final class PointerLock {
    static let shared = PointerLock()
    /// What the patched getter answers (it may be asked from any context).
    nonisolated(unsafe) private static var locked = false
    private var patched: Set<ObjectIdentifier> = []

    var wanted = false {
        didSet {
            Self.locked = wanted
            if wanted != oldValue { apply() }
        }
    }

    func apply() {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        for scene in scenes {
            for window in scene.windows {
                guard let root = window.rootViewController else { continue }
                patch(type(of: root))
                root.setNeedsUpdateOfPrefersPointerLocked()
            }
        }
    }

    private func patch(_ cls: AnyClass) {
        let id = ObjectIdentifier(cls)
        guard !patched.contains(id) else { return }
        patched.insert(id)
        let answer: @convention(block) (AnyObject) -> Bool = { _ in PointerLock.locked }
        class_replaceMethod(cls, #selector(getter: UIViewController.prefersPointerLocked),
                            imp_implementationWithBlock(answer), "B@:")
    }
}
