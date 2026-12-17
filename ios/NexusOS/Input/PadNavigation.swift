// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import GameController
import simd
import SwiftUI
import UIKit
import UIKit.UIGestureRecognizerSubclass

// Controller navigation for the menus.
//
// iOS has no focus engine for game controllers (unlike tvOS), so this is our own,
// modelled on the Linux shell's (crates/nexus-app/src/ui/pad_nav.rs and focus_nav.rs):
//
// - Views that can be reached with a controller carry an invisible anchor
//   (`.padFocusable`, the app's button styles, `.padPicker`, `.padSlider` and the toggle
//   style). Anchors are plain UIViews, so their frames, scroll views and which sheet
//   they're in come straight from UIKit.
// - D-pad or left stick moves to the nearest anchor in that direction, A activates,
//   B goes back, LB/RB switch tabs, the Xbox button goes home, Menu opens Settings,
//   X is the focused item's second action (favourite), Y opens Search.
// - A white ring with a green glow shows what's focused, and the focused item grows a
//   little (as on a console dashboard), only while the controller is in use; touching
//   the screen hides it again.
// - While a game is streaming full screen the controller belongs to the game. View +
//   Menu together opens the quick menu, and the game gets no input until it closes.

// MARK: - Input

enum PadDirection {
    case up, down, left, right
}

/// Turns raw controller state into steps: direction with key-repeat, and button
/// presses (on the press, not while held). Same timing as the Linux shell.
struct PadStepper {
    static let threshold: Float = 0.6
    static let repeatDelay: CFTimeInterval = 0.40
    static let repeatInterval: CFTimeInterval = 0.11

    private var held: PadDirection?
    private var nextRepeat: CFTimeInterval = 0
    private var previous: PadButtons = []
    /// Ignore everything until the controller is let go (after a press that switched
    /// screens, or when the menus take the controller back from a game).
    private var waitForRest = true

    mutating func reset() {
        held = nil
        waitForRest = true
    }

    mutating func step(buttons: PadButtons, stick: SIMD2<Float>, now: CFTimeInterval) -> (PadDirection?, PadButtons) {
        var direction: PadDirection?
        if buttons.contains(.dpadUp) {
            direction = .up
        } else if buttons.contains(.dpadDown) {
            direction = .down
        } else if buttons.contains(.dpadLeft) {
            direction = .left
        } else if buttons.contains(.dpadRight) {
            direction = .right
        } else if simd_length(stick) > Self.threshold {
            direction = abs(stick.x) > abs(stick.y) ? (stick.x > 0 ? .right : .left) : (stick.y > 0 ? .up : .down)
        }
        if waitForRest {
            if buttons.isEmpty && direction == nil { waitForRest = false }
            previous = buttons
            held = direction
            return (nil, [])
        }
        let pressed = buttons.subtracting(previous)
        previous = buttons
        var move: PadDirection?
        if let direction {
            if direction != held {
                held = direction
                nextRepeat = now + Self.repeatDelay
                move = direction
            } else if now >= nextRepeat {
                nextRepeat = now + Self.repeatInterval
                move = direction
            }
        } else {
            held = nil
        }
        return (move, pressed)
    }
}

// MARK: - Anchors

/// An invisible marker over something the controller can reach.
final class PadAnchorView: UIView {
    var action: (() -> Void)?
    var secondary: (() -> Void)?
    /// Left/right change a value (pickers, sliders) instead of moving.
    var adjust: ((Int) -> Void)?
    /// A back scope (a pushed page or a sheet) rather than something to focus.
    var back: (() -> Void)?
    /// Focus stays inside this view's frame while it's on screen (pop-up cards).
    var trapsFocus = false
    var cornerRadius: CGFloat = 12
    /// Higher wins when a screen picks its first focus.
    var priority = 0
    /// Told when the focus lands on this item and when it leaves (to lift the item).
    var onLit: ((Bool) -> Void)?

    var focusable: Bool { back == nil && (action != nil || adjust != nil) }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        accessibilityElementsHidden = true
        backgroundColor = .clear
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool { false }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { PadNavigator.shared.register(self) }
    }
}

struct PadAnchor: UIViewRepresentable {
    var action: (() -> Void)?
    var secondary: (() -> Void)?
    var adjust: ((Int) -> Void)?
    var back: (() -> Void)?
    var trapsFocus = false
    var radius: CGFloat = 12
    var priority = 0
    var onLit: ((Bool) -> Void)?

    func makeUIView(context: Context) -> PadAnchorView { PadAnchorView() }

    func updateUIView(_ view: PadAnchorView, context: Context) {
        view.action = action
        view.secondary = secondary
        view.adjust = adjust
        view.back = back
        view.trapsFocus = trapsFocus
        view.cornerRadius = radius
        view.priority = priority
        view.onLit = onLit
    }
}

/// Adds the anchor only while a controller is connected, so touch-only use is unchanged.
private struct PadAnchorModifier: ViewModifier {
    @ObservedObject private var pads = PadNavigator.shared
    @Environment(\.isEnabled) private var enabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let anchor: PadAnchor
    var background = false
    /// How much the item grows while focused (1 for none).
    var lift: CGFloat = PadLift.standard
    @State private var lit = false

    @ViewBuilder func body(content: Content) -> some View {
        if background {
            content.background {
                if pads.connected { anchor.allowsHitTesting(false).accessibilityHidden(true) }
            }
        } else if pads.connected {
            content
                .overlay {
                    if enabled {
                        anchor.with(onLit: { on in if lit != on { lit = on } })
                            .allowsHitTesting(false).accessibilityHidden(true)
                    }
                }
                .scaleEffect(lit && !reduceMotion ? lift : 1)
                .shadow(color: .black.opacity(lit && lift > 1 ? 0.45 : 0), radius: lit ? 14 : 0, y: lit ? 6 : 0)
                .zIndex(lit ? 1 : 0)
                .animation(.spring(duration: 0.22, bounce: 0.25), value: lit)
        } else {
            content
        }
    }
}

/// How much a focused item grows: tiles and buttons a little, rows and switches not at
/// all (they sit in lists, where growing would overlap their neighbours).
enum PadLift {
    static let standard: CGFloat = 1.05
    static let none: CGFloat = 1
}

private extension PadAnchor {
    func with(onLit: @escaping (Bool) -> Void) -> PadAnchor {
        var copy = self
        copy.onLit = onLit
        return copy
    }
}

/// A back scope that calls the view's own dismiss (pops a page, closes a sheet).
private struct PadDismissModifier: ViewModifier {
    @Environment(\.dismiss) private var dismiss

    func body(content: Content) -> some View {
        content.modifier(PadAnchorModifier(anchor: PadAnchor(back: { dismiss() }), background: true))
    }
}

extension View {
    /// Reachable with the controller; A runs `action`, X runs `secondary`. `lift` is how
    /// much it grows while focused.
    func padFocusable(radius: CGFloat = 12, priority: Int = 0, lift: CGFloat = PadLift.standard,
                      secondary: (() -> Void)? = nil, action: @escaping () -> Void) -> some View {
        modifier(PadAnchorModifier(anchor: PadAnchor(action: action, secondary: secondary, radius: radius,
                                                     priority: priority), lift: lift))
    }

    /// Left and right step through `values`; A moves to the next one (wrapping round).
    func padPicker<V: Hashable>(_ selection: Binding<V>, _ values: [V], radius: CGFloat = 10) -> some View {
        func stepSelection(_ by: Int, wrap: Bool) {
            guard !values.isEmpty else { return }
            let i = values.firstIndex(of: selection.wrappedValue) ?? 0
            var next = i + by
            if wrap {
                next = (next % values.count + values.count) % values.count
            } else {
                next = min(max(next, 0), values.count - 1)
            }
            if next != i || values.firstIndex(of: selection.wrappedValue) == nil {
                selection.wrappedValue = values[next]
            }
        }
        return modifier(PadAnchorModifier(anchor: PadAnchor(action: { stepSelection(1, wrap: true) },
                                                            adjust: { stepSelection($0, wrap: false) }, radius: radius),
                                          lift: PadLift.none))
    }

    /// Left and right move the slider by `step` (a twentieth of the range by default).
    func padSlider<V: BinaryFloatingPoint>(_ value: Binding<V>, in range: ClosedRange<V>, step: V? = nil,
                                           radius: CGFloat = 10) -> some View {
        let size = step ?? (range.upperBound - range.lowerBound) / 20
        return modifier(PadAnchorModifier(anchor: PadAnchor(adjust: { by in
            let next = value.wrappedValue + size * V(by)
            value.wrappedValue = min(max(next, range.lowerBound), range.upperBound)
        }, radius: radius), lift: PadLift.none))
    }

    /// B closes this pushed page or sheet.
    func padDismissable() -> some View { modifier(PadDismissModifier()) }

    /// A pop-up: focus stays inside it and B runs `back`.
    func padTrap(back: @escaping () -> Void) -> some View {
        modifier(PadAnchorModifier(anchor: PadAnchor(back: back, trapsFocus: true), background: true))
    }

    /// The button keeps `style`'s look and becomes reachable with the controller.
    func padButtonStyle<S: PrimitiveButtonStyle>(_ style: S, radius: CGFloat = 12) -> some View {
        buttonStyle(PadButtonStyle(base: style, radius: radius))
    }

    /// A confirmation: the system's dialog for touch, a card the controller can answer
    /// while it's in use (system dialogs can't be reached with a controller).
    func padConfirm(_ title: String, isPresented: Binding<Bool>, actionTitle: String,
                    action: @escaping () -> Void) -> some View {
        modifier(PadConfirmModifier(title: title, isPresented: isPresented, actionTitle: actionTitle, action: action))
    }
}

struct PadButtonStyle<Base: PrimitiveButtonStyle>: PrimitiveButtonStyle {
    let base: Base
    var radius: CGFloat = 12

    func makeBody(configuration: Configuration) -> some View {
        Button(configuration)
            .buttonStyle(base)
            .padFocusable(radius: radius) { configuration.trigger() }
    }
}

/// The system switch, reachable with the controller (A flips it).
struct PadToggleStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Toggle(configuration)
            .toggleStyle(.switch)
            .padFocusable(radius: 10, lift: PadLift.none) { configuration.isOn.toggle() }
    }
}

/// A NavigationLink(value:) the controller can open too.
struct PadLink<Value: Hashable, Label: View>: View {
    @Environment(\.padPush) private var push
    let value: Value
    var radius: CGFloat = Metrics.tileRadius
    var secondary: (() -> Void)?
    @ViewBuilder let label: () -> Label

    var body: some View {
        NavigationLink(value: value, label: label)
            .buttonStyle(.plain)
            .padFocusable(radius: radius, secondary: secondary) { push(value) }
    }
}

private struct PadPushKey: EnvironmentKey {
    static let defaultValue: (AnyHashable) -> Void = { _ in }
}

extension EnvironmentValues {
    /// Pushes a value onto the current tab's navigation stack (for controller activation
    /// of NavigationLink(value:), which can't be triggered from code).
    var padPush: (AnyHashable) -> Void {
        get { self[PadPushKey.self] }
        set { self[PadPushKey.self] = newValue }
    }
}

private struct PadConfirmModifier: ViewModifier {
    @ObservedObject private var mode = PadNavigator.shared.mode
    let title: String
    @Binding var isPresented: Bool
    let actionTitle: String
    let action: () -> Void

    func body(content: Content) -> some View {
        content
            .confirmationDialog(title, isPresented: Binding(get: { isPresented && !mode.active },
                                                            set: { isPresented = $0 })) {
                Button(actionTitle, role: .destructive, action: action)
            }
            .overlay {
                if isPresented && mode.active {
                    PadConfirmCard(title: title, actionTitle: actionTitle,
                                   action: { isPresented = false; action() },
                                   cancel: { isPresented = false })
                }
            }
    }
}

private struct PadConfirmCard: View {
    let title: String
    let actionTitle: String
    let action: () -> Void
    let cancel: () -> Void

    var body: some View {
        ZStack {
            Color.black.opacity(0.55).ignoresSafeArea().onTapGesture(perform: cancel)
            VStack(spacing: 12) {
                Text(title).font(.headline).multilineTextAlignment(.center).padding(.bottom, 4)
                Button(actionTitle, role: .destructive, action: action)
                    .buttonStyle(.nexus(.destructive, fullWidth: true))
                Button("Cancel", action: cancel)
                    .buttonStyle(NexusButtonStyle(kind: .secondary, fullWidth: true, padPriority: 1))
            }
            .padding(20)
            .frame(maxWidth: 340)
            .background(Theme.card, in: .rect(cornerRadius: Metrics.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous).strokeBorder(Theme.cardBorder))
            .padTrap(back: cancel)
            .padding(24)
        }
        .transition(.opacity)
    }
}

// MARK: - Navigator

/// What the main screen offers the controller: its tabs, Settings and the way home.
struct PadShell {
    var tabs: [String]
    var tab: Binding<String>
    var openSettings: () -> Void
    var closeSheets: () -> Void
    var popToRoot: () -> Void
}

/// Whether the controller is being used for the menus right now (the ring is shown).
@MainActor
final class PadMode: ObservableObject {
    @Published fileprivate(set) var active = false
}

@MainActor
final class PadNavigator: ObservableObject {
    static let shared = PadNavigator()

    /// A controller or keyboard is connected (anchors only exist then).
    @Published private(set) var connected = false
    let mode = PadMode()
    var shell: PadShell?
    /// A menu or confirmation is up over the stream: the controller drives it and the
    /// game gets nothing.
    var streamOverlay = false

    private let anchors = NSHashTable<PadAnchorView>.weakObjects()
    private weak var focused: PadAnchorView?
    private var lastFrame: CGRect?
    private var focusScope = ""
    private var remembered: [String: WeakAnchor] = [:]
    private var scopeChangedAt: CFTimeInterval = 0
    private var stepper = PadStepper()
    private var owned = false
    private var link: CADisplayLink?
    private var observers: [NSObjectProtocol] = []
    private let ring = PadRingView()
    private weak var ringAnchor: PadAnchorView?
    private weak var litAnchor: PadAnchorView?
    private var ringGliding = false
    private var ringTime: CFTimeInterval = 0
    private weak var watchedWindow: UIWindow?
    private var pendingMove: (PadDirection, CFTimeInterval)?
    private var lastClaim: CFTimeInterval = 0

    private final class WeakAnchor {
        weak var view: PadAnchorView?
        init(_ view: PadAnchorView) { self.view = view }
    }

    private init() {
        let center = NotificationCenter.default
        for name in [Notification.Name.GCControllerDidConnect, .GCControllerDidDisconnect,
                     .GCKeyboardDidConnect, .GCKeyboardDidDisconnect,
                     UIApplication.didBecomeActiveNotification, UIApplication.willResignActiveNotification] {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.refresh() }
            })
        }
        refresh()
    }

    // MARK: Game ownership

    private var streamFullScreen: Bool {
        guard let model = AppModel.shared else { return false }
        return model.streaming != nil && !model.minimized
    }

    /// The game has the controller: streaming full screen, connected, nothing over it.
    var gameOwnsController: Bool {
        guard let model = AppModel.shared, streamFullScreen else { return false }
        return model.connected && !streamOverlay
    }

    /// The stream is running but the controller is in the menus: send the game nothing.
    var pausesGame: Bool {
        guard connected, let model = AppModel.shared, model.streaming != nil else { return false }
        return model.minimized || streamOverlay
    }

    // MARK: Lifecycle

    /// Demo mode for screenshots: behaves as if a controller had just been used.
    private static var demoPad: Bool { Demo.on && UserDefaults.standard.bool(forKey: "demoPad") }

    private func refresh() {
        let pads = Self.demoPad || GCController.controllers().contains { $0.extendedGamepad != nil }
            || GCKeyboard.coalesced != nil
        if pads != connected { connected = pads }
        let run = pads && UIApplication.shared.applicationState != .background
        if run, link == nil {
            stepper.reset()
            lastClaim = 0
            let link = CADisplayLink(target: PadDisplayTarget(self), selector: #selector(PadDisplayTarget.tick))
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
            link.add(to: .main, forMode: .common)
            self.link = link
        } else if !run, let link {
            link.invalidate()
            self.link = nil
            setMode(false)
            ring.removeFromSuperview()
        }
    }

    /// Lifts the focused item while the ring is on it, and lets the last one settle.
    private func setLit(_ anchor: PadAnchorView?) {
        guard anchor !== litAnchor else { return }
        litAnchor?.onLit?(false)
        litAnchor = anchor
        anchor?.onLit?(true)
    }

    func register(_ anchor: PadAnchorView) {
        anchors.add(anchor)
    }

    // MARK: Per frame

    fileprivate func tick() {
        let now = CACurrentMediaTime()
        claimSystemButtons(now)
        guard let window = keyWindow else { ring.isHidden = true; setLit(nil); return }
        watchTouches(in: window)

        let owns = !gameOwnsController
        if owns != owned {
            owned = owns
            stepper.reset()
            if !owns { setMode(false) }
        }
        let (buttons, stick) = readPads()
        let (move, pressed) = stepper.step(buttons: buttons, stick: stick, now: now)
        guard owns else { ring.isHidden = true; setLit(nil); return }

        let scope = scopeKey(in: window)
        if Self.demoPad && !mode.active { setMode(true) }
        if scope.key != focusScope {
            if let focused, focused.window != nil { remembered[focusScope] = WeakAnchor(focused) }
            focusScope = scope.key
            scopeChangedAt = now
            focused = nil
            lastFrame = nil
        }
        validateFocus(scope, now: now)

        if let pending = pendingMove, now >= pending.1 {
            pendingMove = nil
            _ = self.move(pending.0, scope: scope, allowScroll: false)
        }
        if move != nil || !pressed.isEmpty { handle(move, pressed, buttons: buttons, scope: scope) }
        drawRing(in: window)
    }

    private func readPads() -> (PadButtons, SIMD2<Float>) {
        var b: PadButtons = []
        var stick = SIMD2<Float>(0, 0)
        for pad in GCController.controllers().compactMap(\.extendedGamepad) {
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
            if pad.buttonMenu.isPressed { b.insert(.menu) }
            if pad.buttonOptions?.isPressed == true { b.insert(.view) }
            if pad.buttonHome?.isPressed == true { b.insert(.nexus) }
            let s = SIMD2(pad.leftThumbstick.xAxis.value, pad.leftThumbstick.yAxis.value)
            if simd_length(s) > simd_length(stick) { stick = s }
        }
        if let controllers = AppModel.shared?.controllers { b = controllers.remapped(b) }
        b.formUnion(readKeyboard())
        return (b, stick)
    }

    /// The keyboard in the menus: arrows move, Return selects, Esc goes back, Page Up and
    /// Page Down (or [ and ]) switch tabs, F1 or ` goes home. Nothing while typing in a
    /// text field or while Settings waits for a key.
    private func readKeyboard() -> PadButtons {
        guard let keys = GCKeyboard.coalesced?.keyboardInput,
              AppModel.shared?.controllers.mkb.listening == nil else { return [] }
        func down(_ code: GCKeyCode) -> Bool { keys.button(forKeyCode: code)?.isPressed == true }
        var b: PadButtons = []
        if down(.upArrow) { b.insert(.dpadUp) }
        if down(.downArrow) { b.insert(.dpadDown) }
        if down(.leftArrow) { b.insert(.dpadLeft) }
        if down(.rightArrow) { b.insert(.dpadRight) }
        if down(.returnOrEnter) || down(.keypadEnter) { b.insert(.a) }
        if down(.escape) { b.insert(.b) }
        if down(.pageUp) || down(.openBracket) { b.insert(.leftShoulder) }
        if down(.pageDown) || down(.closeBracket) { b.insert(.rightShoulder) }
        if down(.F1) || down(.graveAccentAndTilde) { b.insert(.nexus) }
        guard !b.isEmpty, !TextEntry.active else { return [] }
        return b
    }

    /// The Xbox and Menu buttons come to the app instead of iOS while a controller is
    /// connected (the stream sets the same; stopping it hands them back to iOS).
    private func claimSystemButtons(_ now: CFTimeInterval) {
        guard now - lastClaim > 1 else { return }
        lastClaim = now
        for pad in GCController.controllers() {
            guard let g = pad.extendedGamepad else { continue }
            if let home = g.buttonHome, home.preferredSystemGestureState != .alwaysReceive {
                home.preferredSystemGestureState = .alwaysReceive
            }
            if g.buttonMenu.preferredSystemGestureState != .alwaysReceive {
                g.buttonMenu.preferredSystemGestureState = .alwaysReceive
            }
        }
    }

    // MARK: Actions

    private func handle(_ move: PadDirection?, _ pressed: PadButtons, buttons: PadButtons, scope: Scope) {
        if !mode.active {
            setMode(true)
            // The first touch of the stick, D-pad or A after using the screen only shows
            // where focus is.
            if validFocus(scope) == nil { focusInitial(scope) }
            if move != nil || pressed.contains(.a) || pressed.contains(.x) { return }
        }
        if let move {
            if validFocus(scope) == nil {
                focusInitial(scope)
            } else if let anchor = focused, let adjust = anchor.adjust, move == .left || move == .right {
                adjust(move == .left ? -1 : 1)
                haptic()
                Feel.shared.focusMoved()
            } else {
                _ = self.move(move, scope: scope, allowScroll: true)
            }
        }
        let guide = (pressed.contains(.menu) && buttons.contains(.view)) || (pressed.contains(.view) && buttons.contains(.menu))
        if guide {
            if streamFullScreen, let controllers = AppModel.shared?.controllers {
                controllers.onGuide?()
            } else {
                home()
            }
            stepper.reset()
            return
        }
        if pressed.contains(.a), let anchor = validFocus(scope), let action = anchor.action {
            haptic()
            Feel.shared.select()
            action()
        }
        if pressed.contains(.x), let anchor = validFocus(scope), let secondary = anchor.secondary {
            haptic()
            Feel.shared.select(rumble: false)
            secondary()
        }
        if pressed.contains(.b) { back(scope) }
        if pressed.contains(.menu) && !buttons.contains(.view) { menu(scope) }
        if pressed.contains(.nexus) { home() }
        if !scope.covered, scope.trap == nil {
            if pressed.contains(.leftShoulder) { switchTab(-1) }
            if pressed.contains(.rightShoulder) { switchTab(1) }
            if pressed.contains(.y) { select("search") }
        }
    }

    private func back(_ scope: Scope) {
        if let back = scope.trap?.back ?? scope.back?.back {
            haptic()
            Feel.shared.back()
            back()
        }
    }

    private func menu(_ scope: Scope) {
        if scope.trap != nil || scope.covered {
            back(scope)
        } else {
            shell?.openSettings()
        }
    }

    private func home() {
        guard let shell, !streamFullScreen else { return }
        shell.closeSheets()
        shell.tab.wrappedValue = "home"
        shell.popToRoot()
        afterSettling { nav in
            nav.scrollToTop()
            nav.focused = nil
            nav.remembered.removeAll()
        }
    }

    private func switchTab(_ by: Int) {
        guard let shell, !shell.tabs.isEmpty, !streamFullScreen else { return }
        let i = shell.tabs.firstIndex(of: shell.tab.wrappedValue) ?? 0
        let next = (i + by + shell.tabs.count) % shell.tabs.count
        select(shell.tabs[next])
    }

    private func select(_ tab: String) {
        guard let shell, !streamFullScreen else { return }
        haptic()
        shell.tab.wrappedValue = tab
    }

    private func afterSettling(_ work: @escaping (PadNavigator) -> Void) {
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(300))
            work(self)
        }
    }

    private func haptic() {
        guard AppModel.shared?.prefs.hapticFeedback != false else { return }
        UISelectionFeedbackGenerator().selectionChanged()
    }

    // MARK: Mode

    private func setMode(_ on: Bool) {
        if mode.active != on { mode.active = on }
        if !on { ring.isHidden = true; setLit(nil) }
    }

    private func watchTouches(in window: UIWindow) {
        guard watchedWindow !== window else { return }
        watchedWindow = window
        let watcher = TouchWatcher { [weak self] in self?.setMode(false) }
        window.addGestureRecognizer(watcher)
    }

    // MARK: Scope

    private struct Scope {
        var key: String
        var root: UIView
        /// A sheet or the player is over the main screen.
        var covered: Bool
        var back: PadAnchorView?
        var trap: PadAnchorView?
        var candidates: [PadAnchorView]
    }

    private var keyWindow: UIWindow? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
            .filter { $0.session.role == .windowApplication && $0.activationState == .foregroundActive }
        return scenes.flatMap(\.windows).first { $0.isKeyWindow } ?? scenes.first?.windows.first
    }

    private func scopeKey(in window: UIWindow) -> Scope {
        var top = window.rootViewController
        while let next = top?.presentedViewController, !next.isBeingDismissed { top = next }
        let root: UIView = top?.view ?? window
        var backs: [PadAnchorView] = []
        var traps: [PadAnchorView] = []
        var focusables: [PadAnchorView] = []
        for anchor in anchors.allObjects where anchor.window === window && anchor.isDescendant(of: root) && shown(anchor) {
            if anchor.trapsFocus {
                traps.append(anchor)
            } else if anchor.back != nil {
                backs.append(anchor)
            } else if anchor.focusable, anchor.bounds.width > 1, anchor.bounds.height > 1 {
                focusables.append(anchor)
            }
        }
        let trap = traps.max { depth($0) < depth($1) }
        let back = backs.max { depth($0) < depth($1) }
        if let trap {
            let area = trap.convert(trap.bounds, to: nil)
            focusables = focusables.filter { area.contains(frame($0).center) }
        }
        let covered = top !== window.rootViewController
        var key = "\(top.map { ObjectIdentifier($0).hashValue } ?? 0)"
        if let back { key += "/b\(ObjectIdentifier(back).hashValue)" }
        if let trap { key += "/t\(ObjectIdentifier(trap).hashValue)" }
        if !covered, let shell { key += "/\(shell.tab.wrappedValue)" }
        return Scope(key: key, root: root, covered: covered, back: back, trap: trap, candidates: focusables)
    }

    private func shown(_ view: UIView) -> Bool {
        var v: UIView? = view
        while let current = v {
            if current.isHidden || current.alpha < 0.01 { return false }
            v = current.superview
        }
        return true
    }

    private func depth(_ view: UIView) -> Int {
        var n = 0
        var v = view.superview
        while let current = v { n += 1; v = current.superview }
        return n
    }

    private func frame(_ anchor: PadAnchorView) -> CGRect {
        anchor.convert(anchor.bounds, to: nil)
    }

    private func validFocus(_ scope: Scope) -> PadAnchorView? {
        guard let focused, scope.candidates.contains(where: { $0 === focused }) else { return nil }
        return focused
    }

    /// Keeps focus on something real: after a screen change, its first item (or what
    /// was focused when you were last there); after the list changed, the nearest item.
    private func validateFocus(_ scope: Scope, now: CFTimeInterval) {
        if let focused = validFocus(scope) {
            lastFrame = frame(focused)
            return
        }
        guard mode.active, now - scopeChangedAt > 0.35 else { return }
        if let last = lastFrame, focused != nil {
            let target = last.center
            if let near = scope.candidates.min(by: { distance(frame($0).center, target) < distance(frame($1).center, target) }) {
                setFocus(near, reveal: true)
                return
            }
        }
        if let back = remembered[scope.key]?.view, scope.candidates.contains(where: { $0 === back }) {
            setFocus(back, reveal: true)
        } else {
            focusInitial(scope)
        }
    }

    private func focusInitial(_ scope: Scope) {
        let all = scope.candidates
        guard !all.isEmpty else { focused = nil; return }
        let screen = keyWindow?.bounds ?? .zero
        let visible = all.filter { screen.contains(frame($0).center) && insideScrollView($0) }
        let pool = visible.isEmpty ? all.filter { screen.contains(frame($0).center) } : visible
        let ordered = (pool.isEmpty ? all : pool).sorted { a, b in
            if a.priority != b.priority { return a.priority > b.priority }
            let fa = frame(a), fb = frame(b)
            let ra = (fa.minY / 24).rounded(.down), rb = (fb.minY / 24).rounded(.down)
            return ra != rb ? ra < rb : fa.minX < fb.minX
        }
        setFocus(ordered[0], reveal: true)
    }

    /// Content (a scrolling page) rather than a bar or a floating button.
    private func insideScrollView(_ view: UIView) -> Bool {
        var v = view.superview
        while let current = v {
            if current is UIScrollView { return true }
            v = current.superview
        }
        return false
    }

    private func setFocus(_ anchor: PadAnchorView, reveal: Bool) {
        focused = anchor
        lastFrame = frame(anchor)
        if reveal { self.reveal(anchor) }
    }

    // MARK: Moving

    @discardableResult
    private func move(_ direction: PadDirection, scope: Scope, allowScroll: Bool) -> Bool {
        guard let current = validFocus(scope) else { focusInitial(scope); return true }
        let from = frame(current)
        var best: (PadAnchorView, CGFloat)?
        for candidate in scope.candidates where candidate !== current {
            guard let s = score(from: from, to: frame(candidate), direction) else { continue }
            if best == nil || s < best!.1 { best = (candidate, s) }
        }
        if let best {
            setFocus(best.0, reveal: true)
            haptic()
            Feel.shared.focusMoved()
            return true
        }
        // Nothing that way on screen: scroll to bring more in, then try again.
        if allowScroll, scroll(from: current, direction) {
            pendingMove = (direction, CACurrentMediaTime() + 0.25)
            return true
        }
        return false
    }

    /// Lower is better; nil when `to` isn't in that direction. The candidate must start
    /// past the middle of the current item; then the gap along the direction counts,
    /// sideways distance counts three times as much, and centre drift breaks ties.
    private func score(from a: CGRect, to b: CGRect, _ direction: PadDirection) -> CGFloat? {
        let gap: CGFloat, side: CGFloat, drift: CGFloat
        switch direction {
        case .down:
            guard b.minY > a.midY else { return nil }
            gap = max(0, b.minY - a.maxY)
            side = max(0, b.minX - a.maxX, a.minX - b.maxX)
            drift = abs(b.midX - a.midX)
        case .up:
            guard b.maxY < a.midY else { return nil }
            gap = max(0, a.minY - b.maxY)
            side = max(0, b.minX - a.maxX, a.minX - b.maxX)
            drift = abs(b.midX - a.midX)
        case .right:
            guard b.minX > a.midX else { return nil }
            gap = max(0, b.minX - a.maxX)
            side = max(0, b.minY - a.maxY, a.minY - b.maxY)
            drift = abs(b.midY - a.midY)
        case .left:
            guard b.maxX < a.midX else { return nil }
            gap = max(0, a.minX - b.maxX)
            side = max(0, b.minY - a.maxY, a.minY - b.maxY)
            drift = abs(b.midY - a.midY)
        }
        return gap + 3 * side + 0.01 * drift
    }

    /// Scrolls the nearest scroll view that can move that way by most of a screen.
    private func scroll(from view: UIView, _ direction: PadDirection) -> Bool {
        var v = view.superview
        while let current = v {
            if let sv = current as? UIScrollView, sv.isScrollEnabled {
                let inset = sv.adjustedContentInset
                let minOffset = CGPoint(x: -inset.left, y: -inset.top)
                let maxOffset = CGPoint(x: max(minOffset.x, sv.contentSize.width + inset.right - sv.bounds.width),
                                        y: max(minOffset.y, sv.contentSize.height + inset.bottom - sv.bounds.height))
                var offset = sv.contentOffset
                switch direction {
                case .down: offset.y = min(maxOffset.y, offset.y + sv.bounds.height * 0.6)
                case .up: offset.y = max(minOffset.y, offset.y - sv.bounds.height * 0.6)
                case .right: offset.x = min(maxOffset.x, offset.x + sv.bounds.width * 0.6)
                case .left: offset.x = max(minOffset.x, offset.x - sv.bounds.width * 0.6)
                }
                if abs(offset.x - sv.contentOffset.x) > 1 || abs(offset.y - sv.contentOffset.y) > 1 {
                    sv.setContentOffset(offset, animated: true)
                    return true
                }
            }
            v = current.superview
        }
        return false
    }

    /// Scrolls every scroll view around the item so it's in view: rows come to the
    /// middle of the screen, shelves move just enough.
    private func reveal(_ anchor: PadAnchorView) {
        var v = anchor.superview
        while let current = v {
            if let sv = current as? UIScrollView, sv.isScrollEnabled {
                let rect = sv.convert(anchor.bounds, from: anchor)
                let inset = sv.adjustedContentInset
                let visible = sv.bounds.inset(by: inset)
                var offset = sv.contentOffset
                let minOffset = CGPoint(x: -inset.left, y: -inset.top)
                let maxOffset = CGPoint(x: max(minOffset.x, sv.contentSize.width + inset.right - sv.bounds.width),
                                        y: max(minOffset.y, sv.contentSize.height + inset.bottom - sv.bounds.height))
                if maxOffset.y > minOffset.y + 1 {
                    let comfort = visible.insetBy(dx: 0, dy: min(visible.height * 0.12, 80))
                    if rect.minY < comfort.minY || rect.maxY > comfort.maxY {
                        offset.y = rect.midY - inset.top - visible.height / 2
                    }
                }
                if maxOffset.x > minOffset.x + 1 {
                    let margin: CGFloat = 24
                    if rect.minX < visible.minX + margin {
                        offset.x = rect.minX - margin - inset.left
                    } else if rect.maxX > visible.maxX - margin {
                        offset.x = rect.maxX + margin - sv.bounds.width + inset.right
                    }
                }
                offset.x = min(max(offset.x, minOffset.x), maxOffset.x)
                offset.y = min(max(offset.y, minOffset.y), maxOffset.y)
                if abs(offset.x - sv.contentOffset.x) > 0.5 || abs(offset.y - sv.contentOffset.y) > 0.5 {
                    sv.setContentOffset(offset, animated: true)
                }
            }
            v = current.superview
        }
    }

    private func scrollToTop() {
        guard let window = keyWindow else { return }
        let scope = scopeKey(in: window)
        var seen = Set<ObjectIdentifier>()
        for anchor in scope.candidates {
            var v = anchor.superview
            while let current = v {
                if let sv = current as? UIScrollView, seen.insert(ObjectIdentifier(sv)).inserted,
                   sv.contentSize.height > sv.bounds.height {
                    sv.setContentOffset(CGPoint(x: sv.contentOffset.x, y: -sv.adjustedContentInset.top), animated: true)
                }
                v = current.superview
            }
        }
    }

    // MARK: Ring

    private func drawRing(in window: UIWindow) {
        guard mode.active, let focused, focused.window === window else {
            ring.isHidden = true
            setLit(nil)
            return
        }
        setLit(focused)
        var snap = ring.isHidden || UIAccessibility.isReduceMotionEnabled
        if ring.superview !== window {
            window.addSubview(ring)
            snap = true
        } else if window.subviews.last !== ring {
            window.bringSubviewToFront(ring)
        }
        let target = frame(focused).insetBy(dx: -5, dy: -5)
        let now = CACurrentMediaTime()
        let dt = min(max(now - ringTime, 0), 0.1)
        ringTime = now
        if focused !== ringAnchor {
            // Focus moved: glide the ring across instead of jumping. Once it arrives it
            // tracks the anchor exactly again, so scrolling never lags behind.
            ringGliding = ringAnchor != nil && !snap
            ringAnchor = focused
        }
        if snap || !ringGliding {
            if ring.frame != target { ring.frame = target }
        } else {
            let k = CGFloat(1 - exp(-dt * 26))
            let f = ring.frame
            let next = CGRect(x: f.minX + (target.minX - f.minX) * k,
                              y: f.minY + (target.minY - f.minY) * k,
                              width: f.width + (target.width - f.width) * k,
                              height: f.height + (target.height - f.height) * k)
            let close = abs(next.minX - target.minX) < 0.5 && abs(next.minY - target.minY) < 0.5
                && abs(next.width - target.width) < 0.5 && abs(next.height - target.height) < 0.5
            ring.frame = close ? target : next
            if close { ringGliding = false }
        }
        ring.radius = focused.cornerRadius + 5
        ring.isHidden = false
    }
}

private func distance(_ a: CGPoint, _ b: CGPoint) -> CGFloat {
    hypot(a.x - b.x, a.y - b.y)
}

private extension CGRect {
    var center: CGPoint { CGPoint(x: midX, y: midY) }
}

/// The focus ring, console style: a white outline with a thin dark edge inside (so it
/// shows on white art too) and a soft green glow outside.
private final class PadRingView: UIView {
    private let edge = CALayer()

    var radius: CGFloat = 16 {
        didSet {
            if radius != oldValue {
                layer.cornerRadius = radius
                edge.cornerRadius = max(radius - 3, 0)
            }
        }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        backgroundColor = .clear
        let green = UIColor(Theme.accentBright)
        layer.borderColor = UIColor.white.cgColor
        layer.borderWidth = 3
        layer.cornerRadius = radius
        layer.cornerCurve = .continuous
        layer.shadowColor = green.cgColor
        layer.shadowOpacity = 0.9
        layer.shadowRadius = 12
        layer.shadowOffset = .zero
        edge.borderColor = UIColor.black.withAlphaComponent(0.55).cgColor
        edge.borderWidth = 1
        edge.cornerCurve = .continuous
        layer.addSublayer(edge)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        edge.frame = bounds.insetBy(dx: 3, dy: 3)
        CATransaction.commit()
    }

    required init?(coder: NSCoder) { fatalError("not used") }
}

/// Notices touches anywhere (to hide the ring) without taking part in them.
private final class TouchWatcher: UIGestureRecognizer, UIGestureRecognizerDelegate {
    private let onTouch: () -> Void

    init(onTouch: @escaping () -> Void) {
        self.onTouch = onTouch
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false
        delaysTouchesBegan = false
        delaysTouchesEnded = false
        delegate = self
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        onTouch()
        state = .failed
    }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                           shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}

/// CADisplayLink retains its target; this keeps the navigator itself un-retained.
private final class PadDisplayTarget: NSObject {
    weak var owner: PadNavigator?
    init(_ owner: PadNavigator) { self.owner = owner }
    @objc func tick() {
        MainActor.assumeIsolated { owner?.tick() }
    }
}


/// Whether a text field has the keyboard (so menu keys leave it alone).
@MainActor
enum TextEntry {
    private static weak var found: UIResponder?

    static var active: Bool {
        found = nil
        UIApplication.shared.sendAction(#selector(UIResponder.nexusReportFirstResponder), to: nil, from: nil, for: nil)
        return found is UITextInput
    }

    fileprivate static func report(_ responder: UIResponder) { found = responder }
}

extension UIResponder {
    @objc fileprivate func nexusReportFirstResponder() { TextEntry.report(self) }
}
