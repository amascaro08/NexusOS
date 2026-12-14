// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import Foundation
import SwiftUI

/// The last thing you played, kept so Home can offer it back in one press.
struct LastPlayed: Codable, Equatable {
    enum Kind: String, Codable { case console, cloud }
    var kind: Kind
    var consoleId = ""
    var consoleName = ""
    /// The game, when known (a console streamed without a game picks one up from your
    /// title history after the session).
    var game: Game?
    var title: String
    /// When you stopped playing (nil when it only came from the cloud's recent list).
    var at: Date?

    /// Art behind the card and the living background.
    var art: String { game?.backdropArt ?? "" }

    /// "On Living Room · 2 hours ago" or "Cloud · yesterday".
    var subtitle: String {
        let place = kind == .console ? "On \(consoleName)" : "Xbox Cloud Gaming"
        guard let at else { return place }
        return "\(place) · \(Self.ago(at))"
    }

    static func ago(_ date: Date, now: Date = Date()) -> String {
        if now.timeIntervalSince(date) < 90 { return "just now" }
        let f = RelativeDateTimeFormatter()
        f.unitsStyle = .full
        return f.localizedString(for: date, relativeTo: now)
    }
}

/// How a past session on one network went: how long it ran and for how much of it
/// the stream struggled (lag, jitter, loss or a low frame rate).
struct SessionHealth: Codable, Equatable {
    var seconds: Double
    var roughSeconds: Double
    var at: Date

    var roughShare: Double { seconds > 0 ? roughSeconds / seconds : 0 }
}

/// The light before you launch: green (go), amber (may stutter), red (expect trouble).
struct ConnectionHealth: Equatable {
    enum Level: Int, Comparable {
        case unknown, good, fair, poor
        static func < (a: Level, b: Level) -> Bool { a.rawValue < b.rawValue }

        /// A word for small labels ("Good connection"), nil while unknown.
        var word: String? {
            switch self {
            case .unknown: nil
            case .good: "Good connection"
            case .fair: "Fair connection"
            case .poor: "Weak connection"
            }
        }
    }

    var level: Level
    var text: String

    var color: Color {
        switch level {
        case .good: Theme.accentBright
        case .fair: Theme.warn
        case .poor: Color(red: 1, green: 0.38, blue: 0.34)
        case .unknown: Color.gray
        }
    }
}

/// A small glowing dot in the health's colour.
struct ConnectionDot: View {
    let health: ConnectionHealth
    var size: CGFloat = 8

    var body: some View {
        Circle()
            .fill(health.color)
            .frame(width: size, height: size)
            .shadow(color: health.color.opacity(0.8), radius: size * 0.6)
            .accessibilityLabel(health.text)
    }
}

/// The dot with its words, optionally after a place ("Living Room: Xbox is on Wi-Fi").
struct ConnectionLabel: View {
    let health: ConnectionHealth
    var place: String?

    var body: some View {
        HStack(spacing: 8) {
            ConnectionDot(health: health)
            Text(place.map { "\($0): \(health.text)" } ?? health.text)
                .lineLimit(1)
        }
        .font(.footnote.weight(.medium))
        .foregroundStyle(health.level == .good ? Color.primary.opacity(0.85) : health.color)
        .accessibilityElement(children: .combine)
    }
}

extension StreamPrefs {
    /// The Smoothness setting in words.
    var smoothnessLabel: String {
        switch smoothness {
        case "off": "Lowest latency"
        case "smooth": "Smoothest"
        default: "Balanced"
        }
    }
}
