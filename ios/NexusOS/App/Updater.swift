// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import SwiftUI
import UIKit

/// Checks GitHub Releases for a newer iPhone/iPad build (tags `ios-vX.Y.Z`, separate from
/// the Linux `vX.Y.Z` releases) and hands the .ipa to the sideloading app.
///
/// iOS doesn't let an app replace itself. A sideloaded app is installed and re-signed by
/// SideStore, AltStore or a computer tool, so "Update" opens that app with the new
/// build's download link (or downloads the .ipa for Sideloadly and similar tools).
@MainActor
final class AppUpdater: ObservableObject {
    struct Release: Equatable {
        var version: String
        var notes: String
        var ipa: URL
        var page: URL
        var published: Date?
    }

    enum Installer: String, CaseIterable, Identifiable {
        case sideStore, altStore, download
        var id: String { rawValue }
        var label: String {
            switch self {
            case .sideStore: "Install with SideStore"
            case .altStore: "Install with AltStore"
            case .download: "Download the .ipa"
            }
        }
        var scheme: String? {
            switch self {
            case .sideStore: "sidestore"
            case .altStore: "altstore"
            case .download: nil
            }
        }
    }

    static let repo = "amascaro08/NexusOS"

    @Published private(set) var available: Release?
    @Published private(set) var checking = false
    @Published private(set) var lastChecked: Date?
    @Published private(set) var message: String?
    @Published var automatic: Bool {
        didSet { UserDefaults.standard.set(automatic, forKey: "updateAutoCheck") }
    }
    @Published private(set) var skipped: String

    var current: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
    }

    /// An update worth showing on Home (not one the player chose to skip).
    var banner: Release? {
        guard let available, available.version != skipped else { return nil }
        return available
    }

    init() {
        automatic = UserDefaults.standard.object(forKey: "updateAutoCheck") as? Bool ?? true
        skipped = UserDefaults.standard.string(forKey: "updateSkipped") ?? ""
        lastChecked = UserDefaults.standard.object(forKey: "updateLastChecked") as? Date
    }

    /// At launch: at most every six hours, when automatic checks are on.
    func checkIfDue() {
        guard automatic else { return }
        if let lastChecked, Date().timeIntervalSince(lastChecked) < 6 * 3600 { return }
        check()
    }

    func check() {
        guard !checking else { return }
        checking = true
        message = nil
        Task {
            defer { checking = false }
            do {
                let release = try await Self.newest()
                lastChecked = Date()
                UserDefaults.standard.set(lastChecked, forKey: "updateLastChecked")
                if let release, Self.isNewer(release.version, than: current) {
                    available = release
                } else {
                    available = nil
                    message = "NexusOS \(current) is the latest version."
                }
            } catch {
                message = "Couldn't check for updates. \(error.localizedDescription)"
            }
        }
    }

    func skip() {
        guard let available else { return }
        skipped = available.version
        UserDefaults.standard.set(skipped, forKey: "updateSkipped")
    }

    /// Installers present on this device, best first; downloading always works.
    var installers: [Installer] {
        Installer.allCases.filter { i in
            guard let scheme = i.scheme, let url = URL(string: "\(scheme)://") else { return true }
            return UIApplication.shared.canOpenURL(url)
        }
    }

    func install(_ release: Release, with installer: Installer) {
        let target: URL?
        if let scheme = installer.scheme {
            var parts = URLComponents()
            parts.scheme = scheme
            parts.host = "install"
            parts.queryItems = [URLQueryItem(name: "url", value: release.ipa.absoluteString)]
            target = parts.url
        } else {
            target = release.ipa
        }
        if let target { UIApplication.shared.open(target) }
    }

    // MARK: GitHub

    private struct APIRelease: Decodable {
        struct Asset: Decodable {
            let name: String
            let browser_download_url: URL
        }
        let tag_name: String
        let body: String?
        let html_url: URL
        let draft: Bool
        let prerelease: Bool
        let published_at: String?
        let assets: [Asset]
    }

    /// The newest published iOS release that has an .ipa.
    private static func newest() async throws -> Release? {
        var request = URLRequest(url: URL(string: "https://api.github.com/repos/\(repo)/releases?per_page=30")!)
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("NexusOS-iOS", forHTTPHeaderField: "User-Agent")
        request.cachePolicy = .reloadIgnoringLocalCacheData
        let (data, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else {
            throw URLError(.badServerResponse)
        }
        let releases = try JSONDecoder().decode([APIRelease].self, from: data)
        let candidates: [Release] = releases.compactMap { r in
            guard r.tag_name.hasPrefix("ios-v"), !r.draft, !r.prerelease,
                  let ipa = r.assets.first(where: { $0.name.hasSuffix(".ipa") }) else { return nil }
            return Release(version: String(r.tag_name.dropFirst(5)), notes: r.body ?? "",
                           ipa: ipa.browser_download_url, page: r.html_url,
                           published: r.published_at.flatMap { ISO8601DateFormatter().date(from: $0) })
        }
        return candidates.max { isNewer($1.version, than: $0.version) }
    }

    /// Numeric comparison of dotted versions ("0.10.0" > "0.9.3").
    nonisolated static func isNewer(_ a: String, than b: String) -> Bool {
        let parse = { (v: String) in v.split(separator: ".").map { Int($0.prefix { $0.isNumber }) ?? 0 } }
        let x = parse(a), y = parse(b)
        for i in 0..<max(x.count, y.count) {
            let l = i < x.count ? x[i] : 0, r = i < y.count ? y[i] : 0
            if l != r { return l > r }
        }
        return false
    }
}

/// The update prompt: what's new, and how to install it.
struct UpdateCard: View {
    @EnvironmentObject private var updater: AppUpdater
    let release: AppUpdater.Release
    var showDismiss = true

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Image(systemName: "arrow.down.app.fill")
                    .font(.title)
                    .foregroundStyle(Theme.accentBright)
                VStack(alignment: .leading, spacing: 2) {
                    Text("NexusOS \(release.version) is available").font(.headline)
                    Text("You have \(updater.current)").font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer()
                if showDismiss {
                    Button("Later") { updater.skip() }
                        .padButtonStyle(.borderless, radius: 8)
                }
            }
            if !release.notes.isEmpty {
                Text(LocalizedStringKey(release.notes))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .lineLimit(6)
            }
            HStack(spacing: 10) {
                ForEach(updater.installers) { installer in
                    Button(installer.label) { updater.install(release, with: installer) }
                        .buttonStyle(installer == updater.installers.first ? AnyButtonStyle.prominent : .bordered)
                }
            }
            .font(.subheadline.weight(.semibold))
            Link("Release page", destination: release.page).font(.footnote)
        }
        .padding(16)
        .background(Theme.card, in: .rect(cornerRadius: 18))
        .overlay(RoundedRectangle(cornerRadius: 18).stroke(Theme.accentBright.opacity(0.35)))
    }
}

/// Lets a ForEach pick bordered or prominent per button.
struct AnyButtonStyle: PrimitiveButtonStyle {
    static let prominent = AnyButtonStyle(prominent: true)
    static let bordered = AnyButtonStyle(prominent: false)
    let prominent: Bool

    func makeBody(configuration: Configuration) -> some View {
        Group {
            if prominent {
                Button(configuration).buttonStyle(.borderedProminent)
            } else {
                Button(configuration).buttonStyle(.bordered)
            }
        }
        .padFocusable(radius: 10) { configuration.trigger() }
    }
}
