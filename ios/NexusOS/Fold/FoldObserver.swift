// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI
import UIKit

/// The hinge and crease of a foldable iPhone (iPhone Duo), for the view it is attached to.
/// On devices without a hinge it stays `.none` with no division.
struct FoldInfo: Equatable {
    enum Posture: Equatable { case none, closed, partiallyOpen, fullyOpen }
    var posture: Posture = .none
    /// Hinge angle in degrees, when the system reports one.
    var angle: Double?
    /// The crease, in the coordinate space of the view the probe sits behind.
    var division: CGRect?

    /// Half-folded with the crease running across the view: the "laptop" posture.
    /// Without a reported crease, a half-folded view taller than it is wide is
    /// treated the same way, with the crease at the middle.
    func tabletopCrease(in size: CGSize) -> CGRect? {
        guard posture == .partiallyOpen else { return nil }
        if let d = division {
            return d.width > d.height ? d : nil
        }
        guard size.height >= size.width * 0.75 else { return nil }
        return CGRect(x: 0, y: size.height / 2, width: size.width, height: 0)
    }

    var summary: String {
        let p = switch posture {
        case .none: "no hinge"
        case .closed: "closed"
        case .partiallyOpen: "half open"
        case .fullyOpen: "open"
        }
        let a = angle.map { String(format: " %.0f°", $0) } ?? ""
        let d = division.map { String(format: ", crease %.0f×%.0f at %.0f,%.0f", $0.width, $0.height, $0.minX, $0.minY) } ?? ", no crease"
        return "Fold: \(p)\(a)\(d)"
    }
}

/// Put behind a full-size view: `.background(FoldProbe(info: $fold))`.
struct FoldProbe: UIViewRepresentable {
    @Binding var info: FoldInfo

    func makeUIView(context: Context) -> FoldProbeView {
        let view = FoldProbeView()
        view.isUserInteractionEnabled = false
        view.backgroundColor = .clear
        view.onChange = { info in
            if self.info != info { self.info = info }
        }
        return view
    }

    func updateUIView(_ view: FoldProbeView, context: Context) {
        view.onChange = { info in
            if self.info != info { self.info = info }
        }
    }
}

final class FoldProbeView: UIView {
    var onChange: ((FoldInfo) -> Void)?
    private var posture: FoldInfo.Posture = .none
    private var angle: Double?
    private var installed = false

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil, !installed else { return }
        installed = true
        if #available(iOS 27.1, *) {
            let interaction = UIHingeInteraction { [weak self] _, update in
                guard let self else { return }
                if let hinge = update.hinge {
                    let degrees = Double(hinge.angle) * 180 / .pi
                    self.angle = degrees
                    switch hinge.status {
                    case .closed: self.posture = .closed
                    case .partiallyOpen: self.posture = .partiallyOpen
                    case .fullyOpen: self.posture = .fullyOpen
                    default:
                        // Status unknown: judge by the angle (laptop-style is well short of flat).
                        self.posture = degrees > 15 && degrees < 155 ? .partiallyOpen
                            : degrees >= 155 ? .fullyOpen : .none
                    }
                } else {
                    self.posture = .none
                    self.angle = nil
                }
                self.report()
            }
            addInteraction(interaction)
            registerForTraitChanges([UITraitHorizontalSizeClass.self, UITraitVerticalSizeClass.self]) {
                (self: FoldProbeView, _: UITraitCollection) in
                self.setNeedsLayout()
            }
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        report()
    }

    private func report() {
        var info = FoldInfo(posture: posture, angle: angle)
        if #available(iOS 27.1, *) {
            let regions = reservedRegions(kind: .division, options: .includeInactive)
            info.division = (regions.first(where: \.isActive) ?? regions.first)?.frame
        }
        onChange?(info)
    }
}
