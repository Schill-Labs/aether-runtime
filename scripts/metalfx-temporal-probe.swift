// Build with Xcode 26 or later: xcrun --sdk macosx swiftc -O scripts/metalfx-temporal-probe.swift -o /tmp/aether-metalfx
// Run /tmp/aether-metalfx on a Mac with MetalFX temporal support.
import Foundation
import Metal
import MetalFX

func require<T>(_ value: T?, _ reason: String) -> T {
    guard let value else { fatalError(reason) }
    return value
}

let device = require(MTLCreateSystemDefaultDevice(), "No Metal device")
print("GPU: \(device.name)")
let spatial = MTLFXSpatialScalerDescriptor.supportsDevice(device)
let temporal = MTLFXTemporalScalerDescriptor.supportsDevice(device)
print("MetalFX support: spatial=\(spatial) temporal=\(temporal)")
if #available(macOS 26.0, *) {
    print("MetalFX support: temporalDenoise=\(MTLFXTemporalDenoisedScalerDescriptor.supportsDevice(device)) frameInterpolation=\(MTLFXFrameInterpolatorDescriptor.supportsDevice(device)) Metal4Temporal=\(MTLFXTemporalScalerDescriptor.supportsMetal4FX(device))")
}
guard temporal else { exit(2) }

let input = MTLSize(width: 320, height: 192, depth: 1)
let output = MTLSize(width: 640, height: 384, depth: 1)
let descriptor = MTLFXTemporalScalerDescriptor()
descriptor.inputWidth = input.width
descriptor.inputHeight = input.height
descriptor.outputWidth = output.width
descriptor.outputHeight = output.height
descriptor.colorTextureFormat = .rgba16Float
descriptor.depthTextureFormat = .depth32Float
descriptor.motionTextureFormat = .rg16Float
descriptor.outputTextureFormat = .rgba16Float
let scaler = require(descriptor.makeTemporalScaler(device: device), "Could not create MetalFX temporal scaler")

func texture(_ size: MTLSize, _ format: MTLPixelFormat, _ storage: MTLStorageMode, _ usage: MTLTextureUsage) -> any MTLTexture {
    let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: format, width: size.width, height: size.height, mipmapped: false)
    descriptor.storageMode = storage
    descriptor.usage = usage
    return require(device.makeTexture(descriptor: descriptor), "Could not allocate \(format) texture")
}

let color = texture(input, .rgba16Float, .shared, scaler.colorTextureUsage)
let depth = texture(input, .depth32Float, .private, scaler.depthTextureUsage.union(.renderTarget))
let motion = texture(input, .rg16Float, .shared, scaler.motionTextureUsage)
let destination = texture(output, .rgba16Float, .private, scaler.outputTextureUsage)
scaler.colorTexture = color
scaler.depthTexture = depth
scaler.motionTexture = motion
scaler.outputTexture = destination
scaler.inputContentWidth = input.width
scaler.inputContentHeight = input.height
scaler.motionVectorScaleX = 1
scaler.motionVectorScaleY = 1
scaler.preExposure = 1

let row = output.width * 4 * MemoryLayout<Float16>.stride
let byteCount = row * output.height
let readback = require(device.makeBuffer(length: byteCount, options: .storageModeShared), "Could not allocate readback")
let queue = require(device.makeCommandQueue(), "Could not create Metal queue")
let sourceRegion = MTLRegionMake2D(0, 0, input.width, input.height)
let left: [Float16] = [0.8, 0.15, 0.05, 1]
let right: [Float16] = [0.05, 0.25, 0.8, 1]
let stationary = [Float16](repeating: 0, count: input.width * input.height * 2)
stationary.withUnsafeBytes { motion.replace(region: sourceRegion, mipmapLevel: 0, withBytes: $0.baseAddress!, bytesPerRow: input.width * 4) }

for frame in 0..<2 {
    let jitter: Float = frame == 0 ? -0.25 : 0.25
    let source = (0..<(input.width * input.height)).flatMap { index in
        Float(index % input.width) + jitter < Float(input.width) / 2 ? left : right
    }
    source.withUnsafeBytes { color.replace(region: sourceRegion, mipmapLevel: 0, withBytes: $0.baseAddress!, bytesPerRow: input.width * 8) }
    memset(readback.contents(), 0xff, byteCount)

    let command = require(queue.makeCommandBuffer(), "Could not create GPU command buffer")
    let pass = MTLRenderPassDescriptor()
    pass.depthAttachment.texture = depth
    pass.depthAttachment.loadAction = .clear
    pass.depthAttachment.storeAction = .store
    pass.depthAttachment.clearDepth = 0.5
    require(command.makeRenderCommandEncoder(descriptor: pass), "Could not clear depth").endEncoding()

    let resetRequested = frame == 0
    scaler.reset = resetRequested
    scaler.jitterOffsetX = jitter
    scaler.jitterOffsetY = -jitter
    scaler.encode(commandBuffer: command)

    let copy = require(command.makeBlitCommandEncoder(), "Could not create readback encoder")
    copy.copy(from: destination, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0), sourceSize: output, to: readback, destinationOffset: 0, destinationBytesPerRow: row, destinationBytesPerImage: byteCount)
    copy.endEncoding()
    command.commit()
    command.waitUntilCompleted()
    guard command.status == .completed else { fatalError("Metal command failed: \(String(describing: command.error))") }

    let pixels = readback.contents().assumingMemoryBound(to: Float16.self)
    func rgb(_ x: Int, _ y: Int) -> [Float] {
        let offset = (y * output.width + x) * 4
        return (0..<3).map { Float(pixels[offset + $0]) }
    }
    let leftPixel = rgb(output.width / 4, output.height / 2)
    let rightPixel = rgb(output.width * 3 / 4, output.height / 2)
    let finite = (0..<(output.width * output.height)).allSatisfy { pixel in
        (0..<3).allSatisfy { pixels[pixel * 4 + $0].isFinite }
    }
    guard finite,
          zip(leftPixel, left).allSatisfy({ abs($0 - Float($1)) < 0.12 }),
          zip(rightPixel, right).allSatisfy({ abs($0 - Float($1)) < 0.12 })
    else { fatalError("Wrong GPU output: left=\(leftPixel), right=\(rightPixel), finite=\(finite)") }
    let milliseconds = (command.gpuEndTime - command.gpuStartTime) * 1_000
    print("Frame \(frame): resetRequested=\(resetRequested) \(input.width)x\(input.height) -> \(output.width)x\(output.height), \(output.width * output.height) finite RGB pixels, left=\(leftPixel), right=\(rightPixel), commandGpuMs=\(String(format: "%.3f", milliseconds))")
}
print("PASS: native MetalFX temporal GPU output verified")
