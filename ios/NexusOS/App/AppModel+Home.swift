// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import Foundation

/// Home's living parts: what you played last, how past sessions went on each network
/// (for the connection light) and playing alongside friends.
extension AppModel {
    // MARK: - Jump back in

    /// What Home offers to resume: the last thing you played here, or else the first of
    /// your recent cloud games.
    var jumpBackIn: LastPlayed? {
        if var last = lastPlayed {
            switch last.kind {
            case .console:
                if let console = consoles.first(where: { $0.id == last.consoleId }) {
                    last.consoleName = console.name
                    return last
                }
                // The console list hasn't loaded yet; trust what was saved.
                if consoles.isEmpty { return last }
            case .cloud:
                if cloudAvailable, let saved = last.game {
                    last.game = games.first { $0.id == saved.id } ?? saved
                    return last
                }
            }
        }
        guard cloudAvailable, let game = recentGames.first else { return nil }
        let when = titleProgress.first { !game.xboxTitleId.isEmpty && $0.id == game.xboxTitleId }?.lastPlayed
        return LastPlayed(kind: .cloud, game: game, title: game.name, at: when)
    }

    /// Starts `last` again in one go: the same console (waking it if it sleeps) and game,
    /// or the same cloud game, with your current Smoothness and picture settings.
    func resume(_ last: LastPlayed) {
        guard streaming == nil else { return }
        switch last.kind {
        case .console:
            let console = consoles.first { $0.id == last.consoleId }
                ?? Console(id: last.consoleId, name: last.consoleName, powerState: "", consoleType: "",
                           wirelessWarning: false, remoteManagement: true)
            if let game = last.game { play(game, on: console) } else { play(console) }
        case .cloud:
            guard let game = last.game else { return }
            play(games.first { $0.id == game.id } ?? game)
        }
    }

    private func record(_ target: StreamTarget) -> LastPlayed {
        switch target {
        case .console(let c, let g):
            // Streaming the console's home: the game comes from your title history later.
            return LastPlayed(kind: .console, consoleId: c.id, consoleName: c.name, game: g,
                              title: g?.name ?? c.name, at: Date())
        case .game(let g):
            return LastPlayed(kind: .cloud, game: g, title: g.name, at: Date())
        }
    }

    /// After a console session with no game picked in NexusOS, your title history says
    /// what you played; remember that game so Jump back in can start it.
    func fillLastPlayedGame() {
        guard var last = lastPlayed, last.kind == .console, last.game == nil, let ended = last.at else { return }
        let recent = titleProgress.compactMap { t in t.lastPlayed.map { (t, $0) } }.max { $0.1 < $1.1 }
        guard let recent, recent.1 > ended.addingTimeInterval(-6 * 3600),
              recent.1 < ended.addingTimeInterval(15 * 60) else { return }
        let title = recent.0
        guard let game = installed[last.consoleId]?.first(where: { $0.xboxTitleId == title.id })
                ?? self.game(xboxTitleId: title.id) else { return }
        last.game = game
        last.title = game.name
        lastPlayed = last
    }

    // MARK: - Session health

    /// The stream is struggling right now (the same test that offers a lighter picture).
    func isRough(lostDelta: Int) -> Bool {
        stats.rttMs > 110 || stats.jitterMs > 30 || lostDelta > 25 || (stats.fps > 0 && stats.fps < 40)
    }

    func healthKey(console: Console?) -> String {
        (console.map { "console:\($0.id)" } ?? "cloud") + "|" + network.key
    }

    func startSession(_ target: StreamTarget) {
        lastPlayed = record(target)
        guard session == nil else { return }
        var console: Console?
        if case .console(let c, _) = target { console = c }
        session = (healthKey(console: console), Date(), 0, 0, nil)
    }

    func measureSession(rough: Bool) {
        guard connected, var s = session else { return }
        let now = Date()
        if let last = s.lastStats {
            let dt = min(5, now.timeIntervalSince(last))
            s.seconds += dt
            if rough { s.rough += dt }
        }
        s.lastStats = now
        session = s
    }

    /// The session ended (stopped or dropped): note when, and how it went.
    func finishSession() {
        guard let s = session else { return }
        session = nil
        if var last = lastPlayed {
            last.at = Date()
            lastPlayed = last
        }
        guard s.seconds >= 30, !s.key.hasSuffix("|") else { return }
        sessionHealth[s.key] = SessionHealth(seconds: s.seconds, roughSeconds: s.rough, at: Date())
        if let data = try? JSONEncoder().encode(sessionHealth) {
            UserDefaults.standard.set(data, forKey: "sessionHealth")
        }
    }

    // MARK: - Connection light

    /// Green, amber or red before you launch: on a console, what's known about the path
    /// home (mobile data, an Xbox on Wi-Fi, an unsteady network) and how your last session
    /// on this network went; in the cloud, the measured round trip to Xbox Cloud Gaming.
    func connectionHealth(console: Console?) -> ConnectionHealth {
        let n = network
        if n.interface == "offline" { return ConnectionHealth(level: .poor, text: "You're offline") }
        var notes: [(ConnectionHealth.Level, String)] = []
        if let console {
            if n.interface == "Cellular" { notes.append((.fair, "On mobile data")) }
            if console.wirelessWarning { notes.append((.fair, "Your Xbox is on Wi-Fi")) }
        } else if n.rttMs > 0 {
            switch n.quality {
            case .poor: notes.append((.poor, "Slow to the cloud · \(Int(n.rttMs)) ms"))
            case .fair: notes.append((.fair, "OK to the cloud · \(Int(n.rttMs)) ms"))
            default: break
            }
        }
        if n.jitterMs > 35 { notes.append((.fair, "Your network is unsteady")) }
        if n.constrained { notes.append((.fair, "Low Data Mode is on")) }
        if let past = sessionHealth[healthKey(console: console)], Date().timeIntervalSince(past.at) < 14 * 86_400 {
            if past.roughShare > 0.35 {
                notes.append((.poor, "Choppy last time on this network"))
            } else if past.roughShare > 0.12 {
                notes.append((.fair, "A little choppy last time"))
            } else if past.seconds >= 120, !notes.contains(where: { $0.0 == .poor }) {
                // A smooth session here outweighs the general warnings.
                return ConnectionHealth(level: .good, text: "Smooth last time on this network")
            }
        }
        if let worst = notes.max(by: { $0.0 < $1.0 }) {
            return ConnectionHealth(level: worst.0, text: worst.1)
        }
        let link = n.interface.isEmpty ? "" : " on \(n.interface)"
        if console == nil {
            if n.rttMs == 0 { return ConnectionHealth(level: .unknown, text: "Checking connection…") }
            return ConnectionHealth(level: .good, text: "Good connection · \(Int(n.rttMs)) ms")
        }
        return ConnectionHealth(level: .good, text: "Good connection\(link)")
    }

    // MARK: - Friends

    /// The game a friend is playing, if it's in your library or on one of your consoles.
    func playingGame(of friend: Friend) -> Game? {
        let id = friend.playingTitleId
        guard !id.isEmpty else { return nil }
        if let g = game(xboxTitleId: id) { return g }
        for c in consoles {
            if let g = installed[c.id]?.first(where: { $0.xboxTitleId == id }) { return g }
        }
        return nil
    }

    /// Where you could start the game a friend is in: a console it's installed on (woken
    /// if it sleeps), otherwise the cloud.
    func joinTarget(for friend: Friend) -> StreamTarget? {
        let id = friend.playingTitleId
        guard friend.online, !id.isEmpty else { return nil }
        for c in consoles where c.canPlay || c.canWake {
            if let g = installed[c.id]?.first(where: { $0.xboxTitleId == id }) { return .console(c, g) }
        }
        if cloudAvailable, let g = game(xboxTitleId: id) { return .game(g) }
        return nil
    }

    /// Starts the friend's game. Xbox's own join (straight into their session) needs the
    /// multiplayer activity service, which NexusOS doesn't use, so you join from the
    /// guide once the game is up.
    func join(_ friend: Friend) {
        guard streaming == nil, let target = joinTarget(for: friend) else { return }
        switch target {
        case .console(let c, let g?): play(g, on: c)
        case .game(let g): play(g)
        default: return
        }
        show(Toast(icon: "person.2.fill", title: "Starting \(target.title)",
                   detail: "Join \(friend.name) from the Xbox guide once you're in.", image: friend.picture), seconds: 7)
    }
}
