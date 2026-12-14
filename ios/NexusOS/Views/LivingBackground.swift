// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import ImageIO
import SwiftUI
import UIKit

// The living Home background: colours taken from the art of the game you played last,
// drifting slowly as a mesh gradient, so Home looks a little different every evening.
// It's drawn on the GPU at up to 30 fps and stops whenever Home isn't on screen, a game
// is streaming, the app is in the background, Low Power Mode is on, or Reduce Motion
// asks for stillness.

/// Four colours for the mesh, dark enough that white text stays readable.
struct ArtPalette: Equatable, Hashable {
    var rgb: [SIMD3<Double>]

    static let fallback = ArtPalette(rgb: [
        SIMD3(0.05, 0.36, 0.10), SIMD3(0.04, 0.22, 0.20), SIMD3(0.10, 0.30, 0.06), SIMD3(0.05, 0.12, 0.09),
    ])

    func color(_ i: Int, dim: Double = 1) -> Color {
        let c = rgb[i % rgb.count] * dim
        return Color(red: c.x, green: c.y, blue: c.z)
    }
}

enum PaletteExtractor {
    /// The art's strongest hues (weighted by how vivid and how common they are) plus its
    /// overall tone, tamed for a dark background.
    static func extract(from data: Data) -> [SIMD3<Double>]? {
        guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary)
        else { return nil }
        let options = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                       kCGImageSourceThumbnailMaxPixelSize: 48,
                       kCGImageSourceCreateThumbnailWithTransform: true] as CFDictionary
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options) else { return nil }
        let w = image.width, h = image.height
        guard w > 0, h > 0 else { return nil }
        var pixels = [UInt8](repeating: 0, count: w * h * 4)
        let drawn: Bool = pixels.withUnsafeMutableBytes { raw in
            guard let ctx = CGContext(data: raw.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                      space: CGColorSpaceCreateDeviceRGB(),
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
            return true
        }
        guard drawn else { return nil }

        let bins = 12
        var weight = [Double](repeating: 0, count: bins)
        var sum = [SIMD3<Double>](repeating: .zero, count: bins)
        var total = SIMD3<Double>.zero
        var count = 0.0
        for i in stride(from: 0, to: pixels.count, by: 4) {
            let c = SIMD3(Double(pixels[i]), Double(pixels[i + 1]), Double(pixels[i + 2])) / 255
            total += c
            count += 1
            let (hue, sat, val) = hsv(c)
            guard val > 0.12 else { continue }
            let wgt = sat * sat * val + 0.01
            let bin = min(bins - 1, Int(hue * Double(bins)))
            weight[bin] += wgt
            sum[bin] += c * wgt
        }
        guard count > 0 else { return nil }
        let average = total / count
        var picks: [SIMD3<Double>] = []
        var used: [Int] = []
        let ranked = (0..<bins).filter { weight[$0] > 0 }.sorted { weight[$0] > weight[$1] }
        // Prefer hues that aren't next to one already picked, for some variety.
        for bin in ranked where picks.count < 3 {
            if used.contains(where: { abs($0 - bin) <= 1 || abs($0 - bin) >= bins - 1 }), ranked.count > 3 { continue }
            used.append(bin)
            picks.append(sum[bin] / weight[bin])
        }
        for bin in ranked where picks.count < 3 && !used.contains(bin) {
            used.append(bin)
            picks.append(sum[bin] / weight[bin])
        }
        while picks.count < 3 { picks.append(picks.last ?? average) }
        picks.append(average)
        return picks.map(tame)
    }

    /// Keeps the hue, makes it rich but dark.
    static func tame(_ c: SIMD3<Double>) -> SIMD3<Double> {
        let (h, s, v) = hsv(c)
        return rgb(h: h, s: min(0.85, s * 1.15 + 0.06), v: min(0.52, max(0.20, v * 0.72)))
    }

    static func hsv(_ c: SIMD3<Double>) -> (Double, Double, Double) {
        let maxV = max(c.x, c.y, c.z), minV = min(c.x, c.y, c.z)
        let d = maxV - minV
        var h = 0.0
        if d > 0 {
            if maxV == c.x {
                h = ((c.y - c.z) / d).truncatingRemainder(dividingBy: 6)
            } else if maxV == c.y {
                h = (c.z - c.x) / d + 2
            } else {
                h = (c.x - c.y) / d + 4
            }
            h /= 6
            if h < 0 { h += 1 }
        }
        return (h, maxV == 0 ? 0 : d / maxV, maxV)
    }

    static func rgb(h: Double, s: Double, v: Double) -> SIMD3<Double> {
        let i = Int(h * 6) % 6
        let f = h * 6 - Double(Int(h * 6))
        let p = v * (1 - s), q = v * (1 - f * s), t = v * (1 - (1 - f) * s)
        switch i {
        case 0: return SIMD3(v, t, p)
        case 1: return SIMD3(q, v, p)
        case 2: return SIMD3(p, v, t)
        case 3: return SIMD3(p, q, v)
        case 4: return SIMD3(t, p, v)
        default: return SIMD3(v, p, q)
        }
    }
}

/// Remembers each art's colours (on disk too), so Home opens in the right colours.
@MainActor
final class PaletteStore: ObservableObject {
    static let shared = PaletteStore()
    @Published private(set) var current: ArtPalette
    private var art = ""
    private var cache: [String: [Double]]
    private var order: [String]
    private static let key = "artPalettes"

    private init() {
        let saved = UserDefaults.standard.dictionary(forKey: Self.key) as? [String: [Double]] ?? [:]
        cache = saved
        order = Array(saved.keys)
        current = .fallback
        if let last = UserDefaults.standard.string(forKey: Self.key + ".last"), let p = saved[last].flatMap(Self.palette) {
            art = last
            current = p
        }
    }

    func show(art url: String) {
        guard url != art else { return }
        art = url
        guard !url.isEmpty else { current = .fallback; return }
        if let p = cache[url].flatMap(Self.palette) {
            current = p
            UserDefaults.standard.set(url, forKey: Self.key + ".last")
            return
        }
        guard let link = sizedArt(url, width: 120) else { return }
        Task {
            guard let response = try? await URLSession.shared.data(from: link) else { return }
            let data = response.0
            let colours = await Task.detached(priority: .utility) { PaletteExtractor.extract(from: data) }.value
            guard let colours else { return }
            self.remember(url, colours)
            if self.art == url { self.current = ArtPalette(rgb: colours) }
        }
    }

    private func remember(_ url: String, _ colours: [SIMD3<Double>]) {
        cache[url] = colours.flatMap { [$0.x, $0.y, $0.z] }
        order.removeAll { $0 == url }
        order.append(url)
        while order.count > 40 { cache[order.removeFirst()] = nil }
        UserDefaults.standard.set(cache, forKey: Self.key)
        UserDefaults.standard.set(url, forKey: Self.key + ".last")
    }

    private static func palette(_ flat: [Double]) -> ArtPalette? {
        guard flat.count >= 12 else { return nil }
        return ArtPalette(rgb: stride(from: 0, to: 12, by: 3).map { SIMD3(flat[$0], flat[$0 + 1], flat[$0 + 2]) })
    }
}

/// The slowly drifting mesh, fading into the app's background towards the bottom.
struct LivingBackground: View {
    let palette: ArtPalette
    var animate = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let moving = animate && !reduceMotion
        ZStack {
            Theme.background
            ForEach([palette], id: \.self) { p in
                TimelineView(.animation(minimumInterval: 1.0 / 30, paused: !moving)) { context in
                    let t = moving ? context.date.timeIntervalSinceReferenceDate : 0
                    MeshGradient(width: 3, height: 3, points: Self.points(t), colors: [
                        p.color(0), p.color(1), p.color(2),
                        p.color(2, dim: 0.8), p.color(3), p.color(0, dim: 0.8),
                        p.color(3, dim: 0.35), p.color(1, dim: 0.3), p.color(3, dim: 0.35),
                    ], smoothsColors: true)
                }
                .transition(.opacity)
            }
            LinearGradient(stops: [.init(color: .clear, location: 0),
                                   .init(color: Theme.background.opacity(0.55), location: 0.55),
                                   .init(color: Theme.background, location: 1)],
                           startPoint: .top, endPoint: .bottom)
        }
        .animation(.easeInOut(duration: 1.4), value: palette)
        .ignoresSafeArea()
        .accessibilityHidden(true)
    }

    /// Edge points slide along their edge and the middle one wanders, each on its own
    /// slow period, so the pattern never quite repeats.
    private static func points(_ t: Double) -> [SIMD2<Float>] {
        func w(_ speed: Double, _ phase: Double, _ amount: Double) -> Float {
            Float(sin(t * speed + phase) * amount)
        }
        return [
            SIMD2(0, 0), SIMD2(0.5 + w(0.13, 0, 0.22), 0), SIMD2(1, 0),
            SIMD2(0, 0.5 + w(0.19, 1.3, 0.16)), SIMD2(0.5 + w(0.21, 2.1, 0.2), 0.5 + w(0.17, 0.4, 0.14)),
            SIMD2(1, 0.5 + w(0.16, 3.0, 0.16)),
            SIMD2(0, 1), SIMD2(0.5 + w(0.11, 4.2, 0.22), 1), SIMD2(1, 1),
        ]
    }
}
