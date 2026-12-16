// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import CoreGraphics
import Foundation

/// Where a control is pinned. Offsets are measured from this point of the safe area,
/// in design points (scaled to the screen), so a layout keeps its shape on any phone,
/// tablet or folded screen.
enum TouchAnchor: String, Codable, CaseIterable {
    case topLeft, topCenter, topRight, bottomLeft, bottomCenter, bottomRight
}

/// One on-screen control. Actions use the Touch Adaptation Kit vocabulary
/// (`gamepadA`, `leftTrigger`, `leftJoystickDown`, …) so community layouts map 1:1.
struct TouchControl: Codable, Hashable, Identifiable {
    enum Kind: String, Codable { case button, stick, dpad, touchpad }

    var id = UUID().uuidString
    var kind: Kind
    var anchor: TouchAnchor
    var x: Double
    var y: Double
    /// Diameter (or width for wide buttons) in design points.
    var size: Double
    /// Height / width for non-round buttons (1 = round).
    var aspect: Double = 1
    var actions: [String] = []
    /// Layers this control switches on (held, or toggled when `toggle`).
    var layers: [String] = []
    /// Stick and touchpad output: `leftJoystick` or `rightJoystick`.
    var output = ""
    /// Look speed for touchpads; deflection needed for stick actions.
    var sensitivity = 1.0
    /// Stick: actions fire when pulled this far past the rim (nil = on a quick tap).
    var actionThreshold: Double?
    var toggle = false
    /// TAK icon name, or nil for the default label.
    var icon: String?
    /// A picture file from an official layout bundle, drawn on the control.
    var image: String?
    var label: String?
    /// The layer this control belongs to (nil = always shown).
    var layer: String?
    /// Controls in an active layer replace base controls in the same slot.
    var slot: String?
    var hidden = false
    /// Modes this control switches on or off when tapped, on top of what it presses.
    /// A mode is a layer that stays on until switched again: the button that gets into
    /// a car also switches the layout to driving. A control with no actions only
    /// switches (the mode badge, for when the layout guessed wrong).
    var flips: [String]?
}

/// Tilt aiming read from the gyroscope.
struct GyroSpec: Codable, Hashable {
    var output = "rightJoystick"
    var sensitivity = 1.0
    /// Only the horizontal axis (steering).
    var horizontalOnly = false
}

struct TouchLayout: Codable, Hashable, Identifiable {
    enum Source: String, Codable { case builtin, researched, community, official, custom }

    var id: String
    var name: String
    var author = ""
    var source = Source.builtin
    var controls: [TouchControl]
    /// Gyro that is always on with this layout.
    var gyro: GyroSpec?
    /// Gyro switched on by a layer.
    var layerGyro: [String: GyroSpec] = [:]
    /// Games a researched layout is made for (names as the catalog shows them).
    var games: [String]?
    /// Layout ids a game sends while streaming (Xbox touch layout hints), mapped to
    /// this layout's modes. Ids that match a mode's name need no entry.
    var hints: [String: String]?

    /// Every mode the layout's controls switch.
    var modes: Set<String> { Set(controls.flatMap { $0.flips ?? [] }) }

    /// The mode a game's layout hint asks for: `nil` for none of this layout's modes.
    func mode(forHint layoutId: String) -> String? {
        if let mapped = hints?.first(where: { $0.key.caseInsensitiveCompare(layoutId) == .orderedSame }) {
            return mapped.value
        }
        return modes.first { $0.caseInsensitiveCompare(layoutId) == .orderedSame }
    }

    /// Whether a researched layout is made for this game.
    func isMade(for game: Game?) -> Bool {
        guard let name = game?.name, let games else { return false }
        return games.contains { name.localizedCaseInsensitiveContains($0) }
    }
}

/// What a game asked of the touch controls while streaming. `seq` changes with every
/// hint, so the same hint twice still applies twice.
struct TouchHint: Equatable {
    enum Action: String { case show, `default`, hide }
    var seq = 0
    var action: Action
    var layoutId: String
}

// MARK: - Action vocabulary

enum TouchAction {
    static let buttons: [String: PadButtons] = [
        "gamepadA": .a, "gamepadB": .b, "gamepadX": .x, "gamepadY": .y,
        "leftBumper": .leftShoulder, "rightBumper": .rightShoulder,
        "leftThumb": .leftThumb, "rightThumb": .rightThumb,
        "view": .view, "menu": .menu, "nexus": .nexus,
        "dPadUp": .dpadUp, "dPadDown": .dpadDown, "dPadLeft": .dpadLeft, "dPadRight": .dpadRight,
    ]

    /// Stick pushes from actions such as `leftJoystickDown`.
    static func stickPush(_ action: String) -> (left: Bool, SIMD2<Float>)? {
        let left = action.hasPrefix("leftJoystick")
        guard left || action.hasPrefix("rightJoystick") else { return nil }
        let dir = action.dropFirst(left ? 12 : 13)
        let v: SIMD2<Float> = switch dir {
        case "Up": [0, 1]
        case "Down": [0, -1]
        case "Left": [-1, 0]
        case "Right": [1, 0]
        default: [0, 0]
        }
        return v == .zero ? nil : (left, v)
    }

    /// Everything the editor's "Add" menu offers.
    static let addable: [(String, String)] = [
        ("gamepadA", "A"), ("gamepadB", "B"), ("gamepadX", "X"), ("gamepadY", "Y"),
        ("leftBumper", "LB"), ("rightBumper", "RB"), ("leftTrigger", "LT"), ("rightTrigger", "RT"),
        ("leftThumb", "Left stick click"), ("rightThumb", "Right stick click"),
        ("view", "View"), ("menu", "Menu"), ("nexus", "Xbox"),
        ("dPadUp", "D-pad up"), ("dPadDown", "D-pad down"), ("dPadLeft", "D-pad left"), ("dPadRight", "D-pad right"),
    ]

    static func label(for actions: [String]) -> String {
        guard let first = actions.first else { return "" }
        return switch first {
        case "gamepadA": "A"
        case "gamepadB": "B"
        case "gamepadX": "X"
        case "gamepadY": "Y"
        case "leftBumper": "LB"
        case "rightBumper": "RB"
        case "leftTrigger": "LT"
        case "rightTrigger": "RT"
        case "leftThumb": "LS"
        case "rightThumb": "RS"
        default: ""
        }
    }

    /// SF Symbols for TAK face icons (and the system buttons).
    static func symbol(_ icon: String?, actions: [String]) -> String? {
        if let icon, let s = iconSymbols[icon] { return s }
        return switch actions.first {
        case "view": "rectangle.on.rectangle"
        case "menu": "line.3.horizontal"
        case "nexus": "xbox.logo"
        case "dPadUp": "arrowtriangle.up.fill"
        case "dPadDown": "arrowtriangle.down.fill"
        case "dPadLeft": "arrowtriangle.left.fill"
        case "dPadRight": "arrowtriangle.right.fill"
        default: nil
        }
    }

    private static let iconSymbols: [String: String] = [
        "ability": "sparkles", "ability3": "sparkle", "accept": "checkmark", "add": "plus",
        "aim": "scope", "armor": "shield.fill", "book": "book.fill", "brakePedal": "pedal.brake.fill",
        "brightness": "sun.max.fill", "capture": "camera.fill", "character": "person.fill",
        "close": "xmark", "crouch": "arrow.down.to.line", "dPad": "dpad.fill", "dash": "hare.fill",
        "downArrow": "arrow.down", "emotes": "face.smiling", "enterCar": "car.fill",
        "enterDoor": "door.left.hand.open", "fire": "burst.fill", "gasPedal": "pedal.accelerator.fill",
        "grenade": "circle.circle.fill", "handbrake2": "parkingsign.circle.fill", "health": "cross.case.fill",
        "heavyPunch": "hand.raised.fill", "horn": "horn.fill", "interact": "hand.point.up.left.fill",
        "inventory": "bag.fill", "jump": "arrow.up", "lightPunch": "hand.raised",
        "lightPunch3": "hand.raised.fingers.spread", "look": "eye.fill", "lookBehind": "arrow.uturn.backward",
        "lookBehind2": "arrow.uturn.backward", "map": "map.fill", "medical": "cross.fill",
        "move": "arrow.up.and.down.and.arrow.left.and.right", "notebook": "book.closed.fill",
        "phone": "iphone", "punch": "hand.raised.fill", "radio": "radio", "reload": "arrow.clockwise",
        "repeatRefresh": "arrow.triangle.2.circlepath", "reset": "arrow.counterclockwise",
        "rewind": "backward.fill", "roll": "arrow.2.squarepath", "run": "figure.run", "sprint": "figure.run",
        "steering": "steeringwheel", "stopwatch": "stopwatch.fill", "subtract": "minus",
        "surf": "figure.surfing", "switchCamera": "camera.rotate.fill", "sword": "figure.fencing",
        "throw": "arrow.up.forward", "undo": "arrow.uturn.backward", "walk": "figure.walk",
        "waypoint": "mappin.and.ellipse", "weaponSelect": "arrow.left.arrow.right",
        "zoomIn": "plus.magnifyingglass", "zoomOut": "minus.magnifyingglass",
    ]
}

// MARK: - Built-in layouts

extension TouchLayout {
    private static func button(_ action: String, _ anchor: TouchAnchor, _ x: Double, _ y: Double,
                               _ size: Double, aspect: Double = 1, icon: String? = nil,
                               label: String? = nil) -> TouchControl {
        TouchControl(id: "\(action)-\(Int(x))-\(Int(y))", kind: .button, anchor: anchor, x: x, y: y,
                     size: size, aspect: aspect, actions: [action], icon: icon, label: label)
    }

    private static func stick(_ output: String, _ anchor: TouchAnchor, _ x: Double, _ y: Double,
                              _ size: Double = 124) -> TouchControl {
        TouchControl(id: output, kind: .stick, anchor: anchor, x: x, y: y, size: size, output: output)
    }

    private static var systemButtons: [TouchControl] {
        [button("view", .bottomCenter, -62, -27, 42),
         button("nexus", .bottomCenter, 0, -27, 42),
         button("menu", .bottomCenter, 62, -27, 42)]
    }

    /// The classic Xbox controller.
    static let standard = TouchLayout(id: "builtin.standard", name: "Standard", controls: [
        button("leftTrigger", .topLeft, 68, 36, 92, aspect: 0.48),
        button("rightTrigger", .topRight, -68, 36, 92, aspect: 0.48),
        button("leftBumper", .topLeft, 68, 85, 92, aspect: 0.41),
        button("rightBumper", .topRight, -68, 85, 92, aspect: 0.41),
        stick("leftJoystick", .bottomLeft, 84, -180),
        TouchControl(id: "dpad", kind: .dpad, anchor: .bottomLeft, x: 176, y: -58, size: 116),
        stick("rightJoystick", .bottomRight, -188, -62),
        button("gamepadY", .bottomRight, -92, -252, 60),
        button("gamepadX", .bottomRight, -154, -190, 60),
        button("gamepadB", .bottomRight, -30, -190, 60),
        button("gamepadA", .bottomRight, -92, -128, 60),
    ] + systemButtons)

    /// Driving: steer with the left stick (or tilt), big pedals on the right.
    static let racing = TouchLayout(id: "builtin.racing", name: "Racing", controls: [
        stick("leftJoystick", .bottomLeft, 100, -110, 150),
        button("rightTrigger", .bottomRight, -70, -120, 104, aspect: 1.55, icon: "gasPedal"),
        button("leftTrigger", .bottomRight, -190, -96, 96, aspect: 1.05, icon: "brakePedal"),
        button("gamepadA", .bottomRight, -190, -210, 52, icon: "handbrake2"),
        button("gamepadB", .bottomRight, -250, -160, 52),
        button("gamepadX", .bottomRight, -250, -48, 52),
        button("gamepadY", .topRight, -150, 50, 52, icon: "lookBehind"),
        button("leftBumper", .topLeft, 68, 40, 92, aspect: 0.45),
        button("rightBumper", .topRight, -60, 40, 92, aspect: 0.45),
        TouchControl(id: "dpad", kind: .dpad, anchor: .topLeft, x: 210, y: 70, size: 96),
    ] + systemButtons)

    /// Shooters: move on the left, look by swiping the right side, fire and aim
    /// within thumb reach.
    static let shooter = TouchLayout(id: "builtin.shooter", name: "Shooter", controls: [
        stick("leftJoystick", .bottomLeft, 100, -120, 140),
        TouchControl(id: "look", kind: .touchpad, anchor: .bottomRight, x: -230, y: -150, size: 230,
                     aspect: 0.85, output: "rightJoystick", sensitivity: 1, icon: "look"),
        button("rightTrigger", .bottomRight, -64, -200, 74, icon: "fire"),
        button("leftTrigger", .bottomLeft, 230, -210, 64, icon: "aim"),
        button("gamepadA", .bottomRight, -64, -96, 60, icon: "jump"),
        button("gamepadB", .bottomRight, -132, -46, 54, icon: "crouch"),
        button("gamepadX", .bottomRight, -130, -290, 52, icon: "reload"),
        button("gamepadY", .bottomRight, -54, -296, 52, icon: "weaponSelect"),
        button("rightBumper", .topRight, -60, 40, 92, aspect: 0.45, icon: "grenade"),
        button("leftBumper", .topLeft, 68, 40, 92, aspect: 0.45),
        button("rightThumb", .bottomRight, -200, -46, 46),
        TouchControl(id: "dpad", kind: .dpad, anchor: .bottomLeft, x: 240, y: -72, size: 92),
    ] + systemButtons)

    static let builtins = [standard, racing, shooter]

    // MARK: Researched layouts

    /// Layouts made for one game from its control scheme, with modes that switch as
    /// play changes (on foot, driving).
    static let researched = [gtaVI]

    private static func on(_ layer: String, _ slot: String, _ c: TouchControl) -> TouchControl {
        var c = c
        c.id = "\(layer).\(c.id)"
        c.layer = layer
        c.slot = slot
        return c
    }

    private static func slotted(_ slot: String, _ c: TouchControl) -> TouchControl {
        var c = c
        c.slot = slot
        return c
    }

    private static func flipping(_ c: TouchControl, _ modes: [String]) -> TouchControl {
        var c = c
        c.flips = modes
        return c
    }

    /// Grand Theft Auto VI, from the game's Default control scheme for Xbox (on foot:
    /// LB weapon wheel, LT aim, RT fire, A jump, RB cover, clicking the left stick runs,
    /// Y interacts or gets in; in a vehicle: RT accelerate, LT brake, A handbrake, Y gets
    /// out, clicking the left stick is the horn). Y switches to driving and back; the
    /// badge at the top shows the mode and switches it when the layout guessed wrong.
    /// Reload isn't in the published scheme, so B and X keep their letters.
    static let gtaVI: TouchLayout = {
        var run = stick("leftJoystick", .bottomLeft, 100, -120, 140)
        run.actions = ["leftThumb"]      // push to the rim to run
        run.actionThreshold = 0.95
        var walk = TouchControl(id: "mode", kind: .button, anchor: .topCenter, x: 0, y: 34, size: 44,
                                icon: "walk")
        walk.flips = ["driving"]
        var steer = walk
        steer.icon = "steering"
        let look = TouchControl(id: "look", kind: .touchpad, anchor: .bottomRight, x: -230, y: -150,
                                size: 230, aspect: 0.85, output: "rightJoystick", sensitivity: 1, icon: "look")
        var driveLook = look
        driveLook.x = -300; driveLook.y = -200; driveLook.size = 150; driveLook.aspect = 0.8
        let controls: [TouchControl] = [
            // On foot
            slotted("ls", run),
            slotted("look", look),
            slotted("rt", button("rightTrigger", .bottomRight, -64, -200, 74, icon: "fire")),
            slotted("lt", button("leftTrigger", .bottomLeft, 230, -210, 64, icon: "aim")),
            slotted("a", button("gamepadA", .bottomRight, -64, -96, 60, icon: "jump")),
            slotted("b", button("gamepadB", .bottomRight, -132, -46, 54)),
            button("gamepadX", .bottomRight, -130, -290, 52),
            flipping(button("gamepadY", .bottomRight, -54, -296, 56, icon: "enterCar"), ["driving"]),
            button("leftBumper", .bottomLeft, 236, -112, 60, icon: "weaponSelect"),
            button("rightBumper", .topRight, -60, 40, 92, aspect: 0.45, icon: "crouch"),
            TouchControl(id: "dpad", kind: .dpad, anchor: .topLeft, x: 210, y: 70, size: 96),
            slotted("mode", walk),
            // Driving
            on("driving", "ls", stick("leftJoystick", .bottomLeft, 100, -120, 150)),
            on("driving", "look", driveLook),
            on("driving", "rt", button("rightTrigger", .bottomRight, -70, -110, 100, aspect: 1.5, icon: "gasPedal")),
            on("driving", "lt", button("leftTrigger", .bottomRight, -185, -90, 92, aspect: 1.1, icon: "brakePedal")),
            on("driving", "a", button("gamepadA", .bottomRight, -185, -185, 56, icon: "handbrake2")),
            on("driving", "b", button("gamepadB", .bottomRight, -300, -62, 48)),
            on("driving", "mode", steer),
        ] + systemButtons
        var layout = TouchLayout(id: "researched.gta6", name: "GTA VI: on foot and driving", author: "NexusOS",
                                 source: .researched, controls: controls)
        layout.games = ["Grand Theft Auto VI", "GTA VI"]
        layout.hints = ["Driving": "driving", "Vehicle": "driving", "Car": "driving"]
        return layout
    }()
}

// MARK: - Touch Adaptation Kit (community layouts)

/// Converts a TAK layout (`schema_version` 1, as published by the Better xCloud
/// community) into NexusOS controls. Positions follow TAK's regions: a stick or pad in
/// each lower corner ("inner"), buttons on rings around it ("outer"), small buttons
/// along the top ("upper") and bottom middle ("lower").
enum TAKImporter {
    static func layout(id: String, json: [String: Any]) -> TouchLayout? {
        guard let content = json["content"] as? [String: Any] else { return nil }
        var controls: [TouchControl] = []
        var layerGyro: [String: GyroSpec] = [:]
        add(content, layer: nil, into: &controls)
        var gyro = sensors(content["sensors"])
        if let layers = content["layers"] as? [String: Any] {
            for (name, value) in layers {
                guard let layer = value as? [String: Any] else { continue }
                add(layer, layer: name, into: &controls)
                if let g = sensors(layer["sensors"]) { layerGyro[name] = g }
            }
        }
        if gyro == nil, controls.isEmpty { return nil }
        if gyro != nil, layerGyro.values.contains(gyro!) { gyro = nil }
        return TouchLayout(id: id, name: json["name"] as? String ?? "Community",
                           author: json["author"] as? String ?? "", source: .community,
                           controls: controls, gyro: gyro, layerGyro: layerGyro)
    }

    private static func add(_ content: [String: Any], layer: String?, into controls: inout [TouchControl]) {
        for side in ["left", "right"] {
            guard let region = content[side] as? [String: Any] else { continue }
            let right = side == "right"
            let anchor: TouchAnchor = right ? .bottomRight : .bottomLeft
            let cx = right ? -150.0 : 150.0, cy = -130.0
            if let inner = (region["inner"] as? [Any])?.first as? [String: Any],
               var c = control(inner, size: 130) {
                c.anchor = anchor; c.x = cx; c.y = cy
                c.layer = layer; c.slot = "\(side).inner"
                controls.append(c)
            }
            if let outer = region["outer"] as? [Any] {
                let n = outer.count
                let span = min(150.0, Double(max(n - 1, 1)) * 34)
                let step = n > 1 ? span / Double(n - 1) : 0
                let radius = max(108, 60 / max(step * .pi / 180, 0.01))
                for (i, slot) in outer.enumerated() {
                    let rings: [Any] = (slot as? [Any]) ?? [slot]
                    for (ring, item) in rings.enumerated() {
                        guard let spec = item as? [String: Any], var c = control(spec, size: 56) else { continue }
                        // Right side: from just below horizontal-left, up and over the stick.
                        let angle = (right ? 195 - Double(i) * step : -15 + Double(i) * step) * .pi / 180
                        let r = radius + Double(ring) * 64
                        c.anchor = anchor
                        c.x = cx + cos(angle) * r
                        c.y = cy - sin(angle) * r
                        c.layer = layer; c.slot = "\(side).outer.\(i).\(ring)"
                        controls.append(c)
                    }
                }
            }
        }
        if let upper = content["upper"] as? [String: Any] {
            for (key, anchor, dir) in [("right", TouchAnchor.topRight, -1.0), ("left", .topLeft, 1.0)] {
                for (i, item) in ((upper[key] as? [Any]) ?? []).enumerated() {
                    guard let spec = item as? [String: Any], var c = control(spec, size: 44) else { continue }
                    c.anchor = anchor; c.x = dir * (40 + Double(i) * 54); c.y = 34
                    c.layer = layer; c.slot = "upper.\(key).\(i)"
                    controls.append(c)
                }
            }
        }
        if let lower = content["lower"] as? [String: Any] {
            for key in ["leftCenter", "center", "rightCenter"] {
                let items = (lower[key] as? [Any]) ?? []
                for (i, item) in items.enumerated() {
                    guard let spec = item as? [String: Any], var c = control(spec, size: 44) else { continue }
                    let x: Double = switch key {
                    case "leftCenter": -90 - Double(i) * 54
                    case "rightCenter": 90 + Double(i) * 54
                    default: (Double(i) - Double(items.count - 1) / 2) * 54
                    }
                    c.anchor = .bottomCenter; c.x = x; c.y = -30
                    c.layer = layer; c.slot = "lower.\(key).\(i)"
                    controls.append(c)
                }
            }
        }
    }

    private static func control(_ spec: [String: Any], size: Double) -> TouchControl? {
        let type = spec["type"] as? String ?? ""
        // Official layouts switch controls off through the game's state (already filled in).
        if spec["enabled"] as? Bool == false || spec["visible"] as? Bool == false { return nil }
        let scale = (spec["scale"] as? Double) ?? 1
        var (actions, layers) = parseActions(spec["action"])
        let (output, sensitivity) = parseAxis(spec["axis"])
        let face = ((spec["styles"] as? [String: Any])?["default"] as? [String: Any])
            .flatMap { ($0["faceImage"] as? [String: Any]) ?? (($0["knob"] as? [String: Any])?["faceImage"] as? [String: Any]) }
        let icon = face.flatMap { $0["type"] as? String == "icon" ? $0["value"] as? String : nil }
        // Official bundles carry their own pictures; the engine adds each one's file path.
        let image = face.flatMap { $0["type"] as? String == "asset" ? $0["path"] as? String : nil }
        var c: TouchControl
        switch type {
        case "button":
            guard !actions.isEmpty || !layers.isEmpty else { return nil }
            c = TouchControl(kind: .button, anchor: .bottomRight, x: 0, y: 0, size: size)
        case "joystick":
            c = TouchControl(kind: .stick, anchor: .bottomRight, x: 0, y: 0, size: size * min(scale, 1.4))
            c.output = output.isEmpty ? "leftJoystick" : output
            c.actionThreshold = spec["actionThreshold"] as? Double
        case "touchpad":
            let asButton = spec["renderAsButton"] as? Bool ?? false
            c = TouchControl(kind: .touchpad, anchor: .bottomRight, x: 0, y: 0,
                             size: asButton ? max(size, 60) : size * 1.25)
            c.output = output.isEmpty ? "rightJoystick" : output
            c.sensitivity = sensitivity / 5
        case "directionalPad":
            c = TouchControl(kind: .dpad, anchor: .bottomRight, x: 0, y: 0,
                             size: max(size, 96) * min(scale, 1.4) * (size < 100 ? 1.6 : 1))
            actions = []; layers = []
        case "throttle":
            (actions, layers) = parseActions(spec["axisUp"].map { ($0 as? [String: Any])?["output"] ?? $0 })
            if actions.isEmpty { actions = ["rightTrigger"] }
            c = TouchControl(kind: .button, anchor: .bottomRight, x: 0, y: 0, size: size, aspect: 1.5)
        default:
            return nil // blank, gyroscope (handled as sensors)
        }
        c.actions = actions
        c.layers = layers
        c.icon = icon
        c.image = image
        c.toggle = (spec["toggle"] as? Bool) ?? ((spec["toggle"] as? String) == "true")
        return c
    }

    private static func parseActions(_ raw: Any?) -> ([String], [String]) {
        var actions: [String] = [], layers: [String] = []
        for item in (raw as? [Any]) ?? (raw.map { [$0] } ?? []) {
            if let s = item as? String { actions.append(s) }
            if let d = item as? [String: Any], d["type"] as? String == "layer", let t = d["target"] as? String {
                layers.append(t)
            }
        }
        return (actions, layers)
    }

    private static func parseAxis(_ raw: Any?) -> (String, Double) {
        let list = (raw as? [[String: Any]]) ?? ((raw as? [String: Any]).map { [$0] } ?? [])
        guard let first = list.first else { return ("", 5) }
        let output = (first["output"] as? String ?? "")
            .replacingOccurrences(of: "JoystickX", with: "Joystick")
            .replacingOccurrences(of: "JoystickY", with: "Joystick")
        return (output, first["sensitivity"] as? Double ?? 5)
    }

    private static func sensors(_ raw: Any?) -> GyroSpec? {
        guard let list = raw as? [[String: Any]],
              let gyro = list.first(where: { $0["type"] as? String == "gyroscope" }) else { return nil }
        let (output, sensitivity) = parseAxis(gyro["axis"])
        guard output.hasSuffix("Joystick") else { return nil } // mouse outputs aren't supported
        return GyroSpec(output: output, sensitivity: sensitivity)
    }
}
