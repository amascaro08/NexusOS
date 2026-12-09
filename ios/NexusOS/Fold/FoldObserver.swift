// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI
import UIKit

/// The hinge and crease of a foldable iPhone (iPhone Duo), for the view it is attached to.
/// On devices without a hinge it stays `.none` with no division.
struct FoldInfo: Equatable {
    enum Posture: Equatable { case none, closed, partiallyOpen, fullyOpen }
    var posture: Posture = .none
    /// The crease, in the coordinate space of the view the probe sits behind.
    var division: CGRect?

    /// Half-folded with the crease running across the view: the "laptop" posture.
    var isTabletop: Bool {
        guard posture == .partiallyOpen, let d = division else { return false }
        return d.width > d.height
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
    private var installed = false

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil, !installed else { return }
        installed = true
        if #available(iOS 27.1, *) {
            let interaction = UIHingeInteraction { [weak self] _, update in
                guard let self else { return }
                if let hinge = update.hinge {
                    switch hinge.status {
                    case .closed: self.posture = .closed
                    case .partiallyOpen: self.posture = .partiallyOpen
                    case .fullyOpen: self.posture = .fullyOpen
                    default: self.posture = .none
                    }
                } else {
                    self.posture = .none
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
        var info = FoldInfo(posture: posture)
        if #available(iOS 27.1, *) {
            info.division = reservedRegions(kind: .division)
                .first(where: \.isActive)?
                .frame
        }
        onChange?(info)
    }
}
