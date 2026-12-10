// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

import CoreMedia
import CoreVideo
import Metal
import QuartzCore
import VideoToolbox

/// The enhanced picture path: frames are decoded to GPU textures and drawn with one
/// Metal pass that converts colour (BT.709) and sharpens with contrast-adaptive
/// sharpening (strong on soft edges, gentle where the picture is already crisp, so
/// compression noise isn't boosted). Everything happens on the video queue and the
/// frame goes to the screen as soon as it is drawn.
final class SharpenPresenter {
    let layer = CAMetalLayer()
    /// 0 (none) … 1 (strongest).
    var sharpness: Float = 0.5
    /// Fill the view (cropping) instead of fitting the whole picture.
    var fill = false

    private let device: MTLDevice
    private let queue: MTLCommandQueue
    private let pipeline: MTLRenderPipelineState
    private var textureCache: CVMetalTextureCache?
    private var session: VTDecompressionSession?
    private var sessionFormat: CMVideoFormatDescription?

    init?() {
        guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue() else { return nil }
        self.device = device
        self.queue = queue
        do {
            let library = try device.makeLibrary(source: Self.shader, options: nil)
            let descriptor = MTLRenderPipelineDescriptor()
            descriptor.vertexFunction = library.makeFunction(name: "videoVertex")
            descriptor.fragmentFunction = library.makeFunction(name: "videoFragment")
            descriptor.colorAttachments[0].pixelFormat = .bgra8Unorm
            pipeline = try device.makeRenderPipelineState(descriptor: descriptor)
        } catch {
            return nil
        }
        guard CVMetalTextureCacheCreate(kCFAllocatorDefault, nil, device, nil, &textureCache) == kCVReturnSuccess else {
            return nil
        }
        layer.device = device
        layer.pixelFormat = .bgra8Unorm
        layer.framebufferOnly = true
        layer.maximumDrawableCount = 3
        layer.backgroundColor = CGColor(gray: 0, alpha: 1)
        layer.isOpaque = true
    }

    func reset() {
        if let session { VTDecompressionSessionInvalidate(session) }
        session = nil
        sessionFormat = nil
    }

    /// Decodes `sample` and draws it. Returns false if decoding isn't possible (the
    /// caller then uses the standard path).
    func decodeAndPresent(_ sample: CMSampleBuffer, format: CMVideoFormatDescription) -> Bool {
        if session == nil || sessionFormat != format {
            if let session, VTDecompressionSessionCanAcceptFormatDescription(session, formatDescription: format) {
                sessionFormat = format
            } else if !makeSession(format) {
                return false
            }
        }
        guard let session else { return false }
        let status = VTDecompressionSessionDecodeFrame(session, sampleBuffer: sample, flags: [],
                                                       infoFlagsOut: nil) { [weak self] status, _, buffer, _, _ in
            guard status == noErr, let buffer else { return }
            self?.present(buffer)
        }
        if status == kVTInvalidSessionErr {
            reset()
        }
        return status == noErr
    }

    private func makeSession(_ format: CMVideoFormatDescription) -> Bool {
        reset()
        let attributes: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            kCVPixelBufferMetalCompatibilityKey: true,
            kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary,
        ]
        let spec: [CFString: Any] = [
            kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder: true,
        ]
        var created: VTDecompressionSession?
        let status = VTDecompressionSessionCreate(allocator: kCFAllocatorDefault, formatDescription: format,
                                                  decoderSpecification: spec as CFDictionary,
                                                  imageBufferAttributes: attributes as CFDictionary,
                                                  outputCallback: nil, decompressionSessionOut: &created)
        guard status == noErr, let created else { return false }
        VTSessionSetProperty(created, key: kVTDecompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        session = created
        sessionFormat = format
        return true
    }

    private func texture(_ buffer: CVPixelBuffer, plane: Int, format: MTLPixelFormat) -> MTLTexture? {
        guard let cache = textureCache else { return nil }
        var texture: CVMetalTexture?
        let width = CVPixelBufferGetWidthOfPlane(buffer, plane)
        let height = CVPixelBufferGetHeightOfPlane(buffer, plane)
        guard CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, cache, buffer, nil, format,
                                                        width, height, plane, &texture) == kCVReturnSuccess,
              let texture else { return nil }
        return CVMetalTextureGetTexture(texture)
    }

    private func present(_ buffer: CVPixelBuffer) {
        guard let luma = texture(buffer, plane: 0, format: .r8Unorm),
              let chroma = texture(buffer, plane: 1, format: .rg8Unorm) else { return }
        let size = layer.drawableSize
        guard size.width > 0, size.height > 0, let drawable = layer.nextDrawable(),
              let commands = queue.makeCommandBuffer() else { return }

        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = drawable.texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
        pass.colorAttachments[0].storeAction = .store
        guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return }

        // Where the picture goes, in clip space: fitted or filled, centred.
        let video = CGSize(width: luma.width, height: luma.height)
        let scale = fill ? max(size.width / video.width, size.height / video.height)
            : min(size.width / video.width, size.height / video.height)
        let w = Float(video.width * scale / size.width)
        let h = Float(video.height * scale / size.height)
        var rect = SIMD4<Float>(-w, -h, w, h)
        var params = SIMD2<Float>(sharpness, 0)

        encoder.setRenderPipelineState(pipeline)
        encoder.setVertexBytes(&rect, length: MemoryLayout<SIMD4<Float>>.size, index: 0)
        encoder.setFragmentTexture(luma, index: 0)
        encoder.setFragmentTexture(chroma, index: 1)
        encoder.setFragmentBytes(&params, length: MemoryLayout<SIMD2<Float>>.size, index: 0)
        encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        encoder.endEncoding()
        commands.present(drawable)
        commands.commit()
    }

    private static let shader = """
    #include <metal_stdlib>
    using namespace metal;

    struct VOut { float4 position [[position]]; float2 uv; };

    vertex VOut videoVertex(uint id [[vertex_id]], constant float4 &rect [[buffer(0)]]) {
        float2 corners[4] = { float2(rect.x, rect.y), float2(rect.z, rect.y),
                              float2(rect.x, rect.w), float2(rect.z, rect.w) };
        float2 uvs[4] = { float2(0, 1), float2(1, 1), float2(0, 0), float2(1, 0) };
        VOut out;
        out.position = float4(corners[id], 0, 1);
        out.uv = uvs[id];
        return out;
    }

    constexpr sampler linearSampler(filter::linear, address::clamp_to_edge);

    // BT.709, video range.
    static float3 rgbAt(texture2d<float> luma, texture2d<float> chroma, float2 uv) {
        float y = (luma.sample(linearSampler, uv).r - 16.0 / 255.0) * (255.0 / 219.0);
        float2 c = (chroma.sample(linearSampler, uv).rg - 128.0 / 255.0) * (255.0 / 224.0);
        return float3(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y, y + 1.8556 * c.x);
    }

    fragment float4 videoFragment(VOut in [[stage_in]],
                                  texture2d<float> luma [[texture(0)]],
                                  texture2d<float> chroma [[texture(1)]],
                                  constant float2 &params [[buffer(0)]]) {
        float3 c = rgbAt(luma, chroma, in.uv);
        if (params.x <= 0.0) { return float4(saturate(c), 1); }
        float2 px = 1.0 / float2(luma.get_width(), luma.get_height());
        float3 n = rgbAt(luma, chroma, in.uv + float2(0, -px.y));
        float3 s = rgbAt(luma, chroma, in.uv + float2(0, px.y));
        float3 e = rgbAt(luma, chroma, in.uv + float2(px.x, 0));
        float3 w = rgbAt(luma, chroma, in.uv + float2(-px.x, 0));
        float3 lo = min(c, min(min(n, s), min(e, w)));
        float3 hi = max(c, max(max(n, s), max(e, w)));
        // Contrast-adaptive sharpening: how much room there is before clipping.
        float3 amount = sqrt(saturate(min(lo, 2.0 - hi) / max(hi, 1e-4)));
        float3 weight = amount * (-1.0 / mix(8.0, 5.0, saturate(params.x)));
        float3 result = (c + (n + s + e + w) * weight) / (1.0 + 4.0 * weight);
        return float4(saturate(result), 1);
    }
    """
}
