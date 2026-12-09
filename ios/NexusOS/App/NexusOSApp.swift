// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI

@main
struct NexusOSApp: App {
    @StateObject private var model = AppModel()

    init() {
        // Game art is large and reused across screens; keep plenty of it around.
        URLCache.shared = URLCache(memoryCapacity: 96 << 20, diskCapacity: 768 << 20)
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .environmentObject(model.controllers)
                .tint(Theme.accentBright)
                .preferredColorScheme(.dark)
        }
    }
}

/// The NexusOS palette (shared with the Linux shell's style).
enum Theme {
    static let accent = Color(red: 0x10 / 255, green: 0x7c / 255, blue: 0x10 / 255)
    static let accentBright = Color(red: 0x2e / 255, green: 0xcc / 255, blue: 0x40 / 255)
    static let background = Color(red: 0x0a / 255, green: 0x0c / 255, blue: 0x0b / 255)
    static let tile = Color(red: 0x1e / 255, green: 0x22 / 255, blue: 0x21 / 255)
    static let tileHigh = Color(red: 0x2a / 255, green: 0x2f / 255, blue: 0x2d / 255)
    static let card = Color.white.opacity(0.06)
    static let cardBorder = Color.white.opacity(0.10)
    static let warn = Color(red: 0xf2 / 255, green: 0xc0 / 255, blue: 0x6b / 255)
}
