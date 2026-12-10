// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import AVFoundation
import CoreMedia
import UIKit
import VideoToolbox

/// Turns the engine's Annex-B access units into sample buffers for an
/// `AVSampleBufferDisplayLayer`: hardware decode, shown as soon as decoded (no clock),
/// so latency stays as low as the network allows.
final class H264Renderer {
    let layer = AVSampleBufferDisplayLayer()
    /// The sharpened picture (Metal); nil where Metal isn't available.
    let enhanced = SharpenPresenter()
    /// Called (on the video queue) when the picture can't continue without a keyframe.
    var onNeedsKeyframe: (() -> Void)?
    /// Called (on the video queue) for every frame handed to the decoder.
    var onFrame: (() -> Void)?

    private let queue = DispatchQueue(label: "com.nexusos.video", qos: .userInteractive)
    private var format: CMVideoFormatDescription?
    private var sps = Data()
    private var pps = Data()
    private var lastKeyframeRequest = Date.distantPast
    private var pendingCapture: ((CGImage?) -> Void)?
    private var captureDeadline = Date.distantPast
    /// Queue-owned copies of the picture options.
    private var useEnhanced = false

    /// Sharpening strength (0 = off, the standard picture path) and fill (crop to the
    /// view instead of fitting). Call on the main thread.
    func setPicture(sharpness: Float, fill: Bool) {
        let on = sharpness > 0 && enhanced != nil
        layer.videoGravity = fill ? .resizeAspectFill : .resizeAspect
        enhanced?.layer.isHidden = !on
        layer.isHidden = on
        queue.async { [weak self] in
            guard let self else { return }
            enhanced?.sharpness = sharpness
            enhanced?.fill = fill
            if on != useEnhanced {
                useEnhanced = on
                if on {
                    layer.sampleBufferRenderer.flush(removingDisplayedImage: true, completionHandler: nil)
                } else {
                    enhanced?.reset()
                }
                // The new path needs a keyframe to start from.
                lastKeyframeRequest = .distantPast
                requestKeyframe()
            }
        }
    }

    init() {
        layer.videoGravity = .resizeAspect
        layer.backgroundColor = UIColor.black.cgColor
        enhanced?.layer.isHidden = true
    }

    func enqueue(_ accessUnit: Data) {
        queue.async { [weak self] in self?.process(accessUnit) }
    }

    /// Grabs a still of the stream: asks for a keyframe and decodes it on the side
    /// (the display layer's own frames can't be read back). `done` runs on the main queue.
    func capture(_ done: @escaping (CGImage?) -> Void) {
        queue.async { [weak self] in
            guard let self else { return }
            pendingCapture = { image in DispatchQueue.main.async { done(image) } }
            captureDeadline = Date().addingTimeInterval(4)
            lastKeyframeRequest = .distantPast
            requestKeyframe()
        }
    }

    func reset() {
        queue.async { [weak self] in
            guard let self else { return }
            format = nil
            sps = Data()
            pps = Data()
            layer.sampleBufferRenderer.flush(removingDisplayedImage: true, completionHandler: nil)
            enhanced?.reset()
        }
    }

    // MARK: - Annex-B → AVCC

    private static func nalUnits(_ data: Data) -> [Data] {
        var units: [Data] = []
        data.withUnsafeBytes { raw in
            let p = raw.bindMemory(to: UInt8.self)
            let n = p.count
            var i = 0
            var start = -1
            while i + 3 <= n {
                if p[i] == 0, p[i + 1] == 0, p[i + 2] == 1 {
                    if start >= 0 {
                        var end = i
                        while end > start, p[end - 1] == 0 { end -= 1 }
                        if end > start { units.append(Data(UnsafeBufferPointer(rebasing: p[start..<end]))) }
                    }
                    i += 3
                    start = i
                } else {
                    i += 1
                }
            }
            if start >= 0, start < n {
                units.append(Data(UnsafeBufferPointer(rebasing: p[start..<n])))
            }
        }
        return units
    }

    private func process(_ accessUnit: Data) {
        var picture: [Data] = []
        var isKeyframe = false
        var newSPS = sps
        var newPPS = pps
        for nal in Self.nalUnits(accessUnit) {
            guard let header = nal.first else { continue }
            switch header & 0x1F {
            case 7: newSPS = nal
            case 8: newPPS = nal
            case 9: continue // access unit delimiter
            case 5:
                isKeyframe = true
                picture.append(nal)
            default: picture.append(nal)
            }
        }
        if !newSPS.isEmpty, !newPPS.isEmpty, newSPS != sps || newPPS != pps || format == nil {
            sps = newSPS
            pps = newPPS
            format = Self.makeFormat(sps: sps, pps: pps)
        }
        guard !picture.isEmpty else { return }
        guard let format else {
            requestKeyframe()
            return
        }
        guard let sample = Self.makeSample(picture, format: format) else { return }
        if let done = pendingCapture {
            if isKeyframe {
                pendingCapture = nil
                done(Self.decodeStill(sample, format: format))
            } else if Date() > captureDeadline {
                pendingCapture = nil
                done(nil)
            }
        }

        if useEnhanced, let enhanced {
            if enhanced.decodeAndPresent(sample, format: format) {
                onFrame?()
                return
            }
            if !isKeyframe {
                requestKeyframe()
                return
            }
        }

        let renderer = layer.sampleBufferRenderer
        if renderer.status == .failed {
            renderer.flush()
            if !isKeyframe {
                requestKeyframe()
                return
            }
        }
        renderer.enqueue(sample)
        onFrame?()
    }

    private func requestKeyframe() {
        let now = Date()
        guard now.timeIntervalSince(lastKeyframeRequest) > 0.5 else { return }
        lastKeyframeRequest = now
        onNeedsKeyframe?()
    }

    private static func decodeStill(_ sample: CMSampleBuffer, format: CMVideoFormatDescription) -> CGImage? {
        var session: VTDecompressionSession?
        let attributes = [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA] as CFDictionary
        guard VTDecompressionSessionCreate(allocator: kCFAllocatorDefault, formatDescription: format,
                                           decoderSpecification: nil, imageBufferAttributes: attributes,
                                           outputCallback: nil, decompressionSessionOut: &session) == noErr,
              let session else { return nil }
        defer { VTDecompressionSessionInvalidate(session) }
        var image: CGImage?
        _ = VTDecompressionSessionDecodeFrame(session, sampleBuffer: sample, flags: [], infoFlagsOut: nil) { status, _, buffer, _, _ in
            guard status == noErr, let buffer else { return }
            VTCreateCGImageFromCVPixelBuffer(buffer, options: nil, imageOut: &image)
        }
        VTDecompressionSessionWaitForAsynchronousFrames(session)
        return image
    }

    private static func makeFormat(sps: Data, pps: Data) -> CMVideoFormatDescription? {
        var format: CMFormatDescription?
        let status: OSStatus = sps.withUnsafeBytes { s in
            pps.withUnsafeBytes { q in
                guard let sBase = s.bindMemory(to: UInt8.self).baseAddress,
                      let qBase = q.bindMemory(to: UInt8.self).baseAddress else { return -1 }
                let pointers: [UnsafePointer<UInt8>] = [sBase, qBase]
                let sizes: [Int] = [sps.count, pps.count]
                return pointers.withUnsafeBufferPointer { pp in
                    sizes.withUnsafeBufferPointer { ss in
                        CMVideoFormatDescriptionCreateFromH264ParameterSets(
                            allocator: kCFAllocatorDefault,
                            parameterSetCount: 2,
                            parameterSetPointers: pp.baseAddress!,
                            parameterSetSizes: ss.baseAddress!,
                            nalUnitHeaderLength: 4,
                            formatDescriptionOut: &format)
                    }
                }
            }
        }
        return status == noErr ? format : nil
    }

    private static func makeSample(_ units: [Data], format: CMVideoFormatDescription) -> CMSampleBuffer? {
        var payload = Data(capacity: units.reduce(0) { $0 + $1.count + 4 })
        for unit in units {
            var length = UInt32(unit.count).bigEndian
            withUnsafeBytes(of: &length) { payload.append(contentsOf: $0) }
            payload.append(unit)
        }
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(
            allocator: kCFAllocatorDefault, memoryBlock: nil, blockLength: payload.count,
            blockAllocator: kCFAllocatorDefault, customBlockSource: nil, offsetToData: 0,
            dataLength: payload.count, flags: 0, blockBufferOut: &block) == kCMBlockBufferNoErr,
            let block else { return nil }
        let copied = payload.withUnsafeBytes { raw -> OSStatus in
            guard let base = raw.baseAddress else { return -1 }
            return CMBlockBufferReplaceDataBytes(with: base, blockBuffer: block,
                                                 offsetIntoDestination: 0, dataLength: payload.count)
        }
        guard copied == kCMBlockBufferNoErr else { return nil }

        var sample: CMSampleBuffer?
        var size = payload.count
        guard CMSampleBufferCreateReady(
            allocator: kCFAllocatorDefault, dataBuffer: block, formatDescription: format,
            sampleCount: 1, sampleTimingEntryCount: 0, sampleTimingArray: nil,
            sampleSizeEntryCount: 1, sampleSizeArray: &size, sampleBufferOut: &sample) == noErr,
            let sample else { return nil }
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: true),
           CFArrayGetCount(attachments) > 0 {
            let dictionary = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(dictionary,
                                 Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                                 Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
        }
        return sample
    }
}

/// Hosts the renderer's layer and keeps it sized to the view (any window size: iPhone,
/// iPad Split View and Stage Manager, external displays).
final class VideoHostView: UIView {
    var renderer: H264Renderer? {
        didSet {
            oldValue?.layer.removeFromSuperlayer()
            oldValue?.enhanced?.layer.removeFromSuperlayer()
            if let renderer {
                layer.addSublayer(renderer.layer)
                if let enhanced = renderer.enhanced { layer.addSublayer(enhanced.layer) }
            }
            setNeedsLayout()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        renderer?.layer.frame = bounds
        if let enhanced = renderer?.enhanced {
            enhanced.layer.frame = bounds
            let scale = window?.screen.nativeScale ?? traitCollection.displayScale
            enhanced.layer.contentsScale = scale
            enhanced.layer.drawableSize = CGSize(width: bounds.width * scale, height: bounds.height * scale)
        }
        CATransaction.commit()
    }
}
