import AppKit
import CoreGraphics
import Foundation
import Metal
import MetalFX
import MetalKit
import QuartzCore
import simd

typealias Vec3 = SIMD3<Float>
typealias Vec4 = SIMD4<Float>

struct Camera: Decodable {
    var x, y, z, yaw, pitch: Float
    var eye: Vec3 { Vec3(x, y, z) }

    func viewProjection(aspect: Float) -> simd_float4x4 {
        let forward = Vec3(-sin(yaw) * cos(pitch), sin(pitch), -cos(yaw) * cos(pitch))
        let right = simd_normalize(simd_cross(forward, Vec3(0, 1, 0)))
        let up = simd_cross(right, forward)
        let view = simd_float4x4(columns: (
            Vec4(right.x, up.x, -forward.x, 0),
            Vec4(right.y, up.y, -forward.y, 0),
            Vec4(right.z, up.z, -forward.z, 0),
            Vec4(-simd_dot(right, eye), -simd_dot(up, eye), simd_dot(forward, eye), 1)
        ))
        let scale: Float = 1 / tan(65 * .pi / 360)
        let near: Float = 0.1
        let far: Float = 400
        let projection = simd_float4x4(columns: (
            Vec4(scale / aspect, 0, 0, 0),
            Vec4(0, scale, 0, 0),
            Vec4(0, 0, far / (near - far), -1),
            Vec4(0, 0, near * far / (near - far), 0)
        ))
        return projection * view
    }
}

struct Scene: Decodable {
    struct Object: Decodable {
        struct Mesh: Decodable {
            let vertices: [Float]
            let indices: [UInt32]
            let color, emission: Vec4
        }
        let name: String
        let position: Vec3
        let tags: [String]
        let meshes: [Mesh]
    }
    let name, sha256: String
    let camera: Camera
    let background, accent: Vec3
    let sun: Vec4
    let objects: [Object]
}

func require<T>(_ value: T?, _ message: String) -> T {
    guard let value else { fatalError(message) }
    return value
}

final class OrbRushRenderer {
    private struct Frame {
        var viewProjection, previousViewProjection: simd_float4x4
        var eye, sky, sun, accent, jitterAndSize: Vec4
    }
    private struct Surface {
        var positionAndGround, colorAndRoughness, emissionAndMetalness: Vec4
    }
    private struct Mesh {
        let vertices, indices: any MTLBuffer
        let indexCount: Int
        var surface: Surface
    }

    let device: any MTLDevice
    let scene: Scene
    let color, motion, depth, scaled: any MTLTexture
    let width = 1280
    let height = 720
    let renderWidth = 640
    let renderHeight = 360
    private let queue: any MTLCommandQueue
    private let scaler: any MTLFXTemporalScaler
    private let scenePipeline, presentationPipeline: any MTLRenderPipelineState
    private let depthState: any MTLDepthStencilState
    private let meshes: [Mesh]
    private var previousProjection: simd_float4x4?
    private var frameIndex = 0

    init(scene: Scene, shader: String) throws {
        let device = require(MTLCreateSystemDefaultDevice(), "No Metal GPU")
        guard MTLFXTemporalScalerDescriptor.supportsDevice(device) else {
            throw CocoaError(.featureUnsupported)
        }
        self.device = device
        self.scene = scene
        queue = require(device.makeCommandQueue(), "Could not create Metal queue")

        let descriptor = MTLFXTemporalScalerDescriptor()
        descriptor.inputWidth = renderWidth
        descriptor.inputHeight = renderHeight
        descriptor.outputWidth = width
        descriptor.outputHeight = height
        descriptor.colorTextureFormat = .rgba16Float
        descriptor.depthTextureFormat = .depth32Float
        descriptor.motionTextureFormat = .rg16Float
        descriptor.outputTextureFormat = .rgba16Float
        let scaler = require(descriptor.makeTemporalScaler(device: device), "Could not create MetalFX temporal scaler")
        self.scaler = scaler
        let color = Self.texture(device, .rgba16Float, renderWidth, renderHeight, scaler.colorTextureUsage.union(.renderTarget))
        let depth = Self.texture(device, .depth32Float, renderWidth, renderHeight, scaler.depthTextureUsage.union(.renderTarget))
        let motion = Self.texture(device, .rg16Float, renderWidth, renderHeight, scaler.motionTextureUsage.union(.renderTarget))
        let scaled = Self.texture(device, .rgba16Float, width, height, scaler.outputTextureUsage.union(.shaderRead))
        self.color = color
        self.depth = depth
        self.motion = motion
        self.scaled = scaled
        scaler.colorTexture = color
        scaler.depthTexture = depth
        scaler.motionTexture = motion
        scaler.outputTexture = scaled
        scaler.inputContentWidth = renderWidth
        scaler.inputContentHeight = renderHeight
        scaler.motionVectorScaleX = 1
        scaler.motionVectorScaleY = 1
        scaler.preExposure = 1

        let library = try device.makeLibrary(source: shader, options: nil)
        let scenePass = MTLRenderPipelineDescriptor()
        scenePass.vertexFunction = library.makeFunction(name: "sceneVertex")
        scenePass.fragmentFunction = library.makeFunction(name: "sceneFragment")
        scenePass.colorAttachments[0].pixelFormat = .rgba16Float
        scenePass.colorAttachments[1].pixelFormat = .rg16Float
        scenePass.depthAttachmentPixelFormat = .depth32Float
        scenePipeline = try device.makeRenderPipelineState(descriptor: scenePass)

        let presentation = MTLRenderPipelineDescriptor()
        presentation.vertexFunction = library.makeFunction(name: "screenVertex")
        presentation.fragmentFunction = library.makeFunction(name: "presentFragment")
        presentation.colorAttachments[0].pixelFormat = .bgra8Unorm
        presentationPipeline = try device.makeRenderPipelineState(descriptor: presentation)
        let depthDescriptor = MTLDepthStencilDescriptor()
        depthDescriptor.depthCompareFunction = .less
        depthDescriptor.isDepthWriteEnabled = true
        depthState = require(device.makeDepthStencilState(descriptor: depthDescriptor), "Could not create scene depth state")

        func buffer<T>(_ values: [T]) -> any MTLBuffer {
            values.withUnsafeBytes {
                require(device.makeBuffer(bytes: $0.baseAddress!, length: $0.count, options: .storageModeShared),
                        "Could not upload exported geometry")
            }
        }
        meshes = try scene.objects.flatMap { object in
            try object.meshes.map { mesh in
                guard mesh.vertices.count.isMultiple(of: 6), !mesh.vertices.isEmpty,
                      mesh.vertices.allSatisfy(\.isFinite), !mesh.indices.isEmpty,
                      mesh.indices.count.isMultiple(of: 3),
                      mesh.indices.allSatisfy({ $0 < mesh.vertices.count / 6 }) else {
                    throw CocoaError(.fileReadCorruptFile)
                }
                let surface = Surface(positionAndGround: Vec4(object.position, object.name == "ground" ? 1 : 0),
                                      colorAndRoughness: mesh.color, emissionAndMetalness: mesh.emission)
                return Mesh(vertices: buffer(mesh.vertices), indices: buffer(mesh.indices),
                            indexCount: mesh.indices.count, surface: surface)
            }
        }
    }

    static func texture(_ device: any MTLDevice, _ format: MTLPixelFormat, _ width: Int, _ height: Int,
                        _ usage: MTLTextureUsage) -> any MTLTexture {
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: format, width: width, height: height, mipmapped: false)
        descriptor.storageMode = .private
        descriptor.usage = usage
        return require(device.makeTexture(descriptor: descriptor), "Could not allocate \(format) texture")
    }

    func encode(camera: Camera, target: any MTLTexture) -> any MTLCommandBuffer {
        let command = require(queue.makeCommandBuffer(), "Could not allocate frame command")
        let projection = camera.viewProjection(aspect: Float(width) / Float(height))
        let sequence: [SIMD2<Float>] = [SIMD2(-0.25, 0.25), SIMD2(0.25, -0.25),
                                        SIMD2(-0.375, -0.125), SIMD2(0.375, 0.125)]
        let jitter = sequence[frameIndex % sequence.count]
        var frame = Frame(viewProjection: projection, previousViewProjection: previousProjection ?? projection,
                          eye: Vec4(camera.eye, 0), sky: Vec4(scene.background, 1),
                          sun: scene.sun, accent: Vec4(scene.accent, 1),
                          jitterAndSize: Vec4(jitter.x, jitter.y, Float(renderWidth), Float(renderHeight)))

        let pass = MTLRenderPassDescriptor()
        for (index, texture) in [color, motion].enumerated() {
            pass.colorAttachments[index].texture = texture
            pass.colorAttachments[index].loadAction = .clear
            pass.colorAttachments[index].storeAction = .store
        }
        let sky = scene.background
        pass.colorAttachments[0].clearColor = MTLClearColorMake(Double(sky.x), Double(sky.y), Double(sky.z), 1)
        pass.colorAttachments[1].clearColor = MTLClearColorMake(0, 0, 0, 0)
        pass.depthAttachment.texture = depth
        pass.depthAttachment.loadAction = .clear
        pass.depthAttachment.storeAction = .store
        pass.depthAttachment.clearDepth = 1
        let raster = require(command.makeRenderCommandEncoder(descriptor: pass), "Could not create scene render pass")
        raster.setRenderPipelineState(scenePipeline)
        raster.setDepthStencilState(depthState)
        raster.setVertexBytes(&frame, length: MemoryLayout<Frame>.stride, index: 1)
        raster.setFragmentBytes(&frame, length: MemoryLayout<Frame>.stride, index: 1)
        for mesh in meshes {
            var surface = mesh.surface
            raster.setVertexBuffer(mesh.vertices, offset: 0, index: 0)
            raster.setVertexBytes(&surface, length: MemoryLayout<Surface>.stride, index: 2)
            raster.setFragmentBytes(&surface, length: MemoryLayout<Surface>.stride, index: 2)
            raster.drawIndexedPrimitives(type: .triangle, indexCount: mesh.indexCount, indexType: .uint32,
                                         indexBuffer: mesh.indices, indexBufferOffset: 0)
        }
        raster.endEncoding()

        scaler.reset = previousProjection == nil
        scaler.jitterOffsetX = jitter.x
        scaler.jitterOffsetY = jitter.y
        scaler.encode(commandBuffer: command)
        previousProjection = projection
        frameIndex += 1

        let output = MTLRenderPassDescriptor()
        output.colorAttachments[0].texture = target
        output.colorAttachments[0].loadAction = .dontCare
        output.colorAttachments[0].storeAction = .store
        let display = require(command.makeRenderCommandEncoder(descriptor: output), "Could not create output pass")
        display.setRenderPipelineState(presentationPipeline)
        display.setFragmentTexture(scaled, index: 0)
        display.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        display.endEncoding()
        return command
    }
}

private struct Readback {
    let buffer: any MTLBuffer
    let stride: Int

    init(_ device: any MTLDevice, _ texture: any MTLTexture, _ bytesPerPixel: Int) {
        stride = (texture.width * bytesPerPixel + 255) & ~255
        buffer = require(device.makeBuffer(length: stride * texture.height, options: .storageModeShared),
                         "Could not allocate texture readback")
    }

    func copy(_ texture: any MTLTexture, using blit: any MTLBlitCommandEncoder) {
        let size = MTLSize(width: texture.width, height: texture.height, depth: 1)
        blit.copy(from: texture, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
                  sourceSize: size, to: buffer, destinationOffset: 0, destinationBytesPerRow: stride,
                  destinationBytesPerImage: buffer.length)
    }
}

func capture(_ renderer: OrbRushRenderer, to url: URL) throws {
    let target = OrbRushRenderer.texture(renderer.device, .bgra8Unorm, renderer.width, renderer.height, .renderTarget)
    let screen = Readback(renderer.device, target, 4)
    let depth = Readback(renderer.device, renderer.depth, 4)
    let motion = Readback(renderer.device, renderer.motion, 4)
    let hdr = Readback(renderer.device, renderer.scaled, 8)
    var camera = renderer.scene.camera
    var depthPixels = 0
    var movingPixels = 0
    var maximumHDR: Float = 0
    for frame in 0..<4 {
        if frame > 0 { camera.x += 0.12 }
        let command = renderer.encode(camera: camera, target: target)
        if frame == 3 {
            let blit = require(command.makeBlitCommandEncoder(), "Could not encode capture")
            screen.copy(target, using: blit)
            depth.copy(renderer.depth, using: blit)
            motion.copy(renderer.motion, using: blit)
            hdr.copy(renderer.scaled, using: blit)
            blit.endEncoding()
        }
        command.commit()
        command.waitUntilCompleted()
        guard command.status == .completed else {
            throw command.error ?? CocoaError(.fileWriteUnknown)
        }
    }

    for y in 0..<renderer.renderHeight {
        let depths = depth.buffer.contents().advanced(by: y * depth.stride).assumingMemoryBound(to: Float.self)
        let vectors = motion.buffer.contents().advanced(by: y * motion.stride).assumingMemoryBound(to: Float16.self)
        for x in 0..<renderer.renderWidth {
            guard depths[x].isFinite, vectors[x * 2].isFinite, vectors[x * 2 + 1].isFinite else {
                throw CocoaError(.fileReadCorruptFile)
            }
            if depths[x] < 1 { depthPixels += 1 }
            if abs(vectors[x * 2]) > 0.01 || abs(vectors[x * 2 + 1]) > 0.01 { movingPixels += 1 }
        }
    }
    for y in 0..<renderer.height {
        let row = hdr.buffer.contents().advanced(by: y * hdr.stride).assumingMemoryBound(to: Float16.self)
        for x in 0..<renderer.width {
            for component in 0..<3 {
                let value = Float(row[x * 4 + component])
                guard value.isFinite else { throw CocoaError(.fileReadCorruptFile) }
                maximumHDR = max(maximumHDR, value)
            }
        }
    }
    guard depthPixels > 100, movingPixels > 100, maximumHDR > 1 else { throw CocoaError(.fileReadCorruptFile) }

    let pixels = Data(bytes: screen.buffer.contents(), count: screen.buffer.length)
    let provider = require(CGDataProvider(data: pixels as CFData), "Could not create image provider")
    let colors = require(CGColorSpace(name: CGColorSpace.sRGB), "Could not create color space")
    let bitmap = CGBitmapInfo.byteOrder32Little.union(CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue))
    let image = require(CGImage(width: renderer.width, height: renderer.height, bitsPerComponent: 8, bitsPerPixel: 32,
                               bytesPerRow: screen.stride, space: colors, bitmapInfo: bitmap, provider: provider,
                               decode: nil, shouldInterpolate: false, intent: .defaultIntent), "Could not render capture")
    let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    try require(png, "Could not encode PNG").write(to: url)
    print("GPU=\(renderer.device.name) scene=\(renderer.scene.name) sourceSHA256=\(renderer.scene.sha256)")
    print("MetalFX temporal: \(renderer.renderWidth)x\(renderer.renderHeight) -> \(renderer.width)x\(renderer.height), 4 frames")
    print("Depth-covered pixels=\(depthPixels) nonzero-motion pixels=\(movingPixels) finite HDR peak=\(maximumHDR)")
    print("PNG=\(url.path)")
}

@MainActor
private final class PreviewView: MTKView {
    var pressed = Set<UInt16>()
    override var acceptsFirstResponder: Bool { true }

    override func keyDown(with event: NSEvent) {
        pressed.insert(event.keyCode)
    }

    override func keyUp(with event: NSEvent) {
        pressed.remove(event.keyCode)
    }

    override func resignFirstResponder() -> Bool {
        pressed.removeAll()
        return super.resignFirstResponder()
    }
}

@MainActor
private final class WindowPreview: NSObject, NSApplicationDelegate, MTKViewDelegate {
    let renderer: OrbRushRenderer
    let smoke: Bool
    private let preview: PreviewView
    private var camera: Camera
    private var window: NSWindow?
    private var frames = 0
    private var lastFrame = CACurrentMediaTime()

    init(renderer: OrbRushRenderer, smoke: Bool) {
        self.renderer = renderer
        self.smoke = smoke
        self.camera = renderer.scene.camera
        self.preview = PreviewView(frame: NSRect(x: 0, y: 0, width: 960, height: 540), device: renderer.device)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        preview.colorPixelFormat = .bgra8Unorm
        preview.autoResizeDrawable = false
        preview.drawableSize = CGSize(width: renderer.width, height: renderer.height)
        preview.preferredFramesPerSecond = 60
        let window = NSWindow(contentRect: preview.frame, styleMask: [.titled, .closable, .miniaturizable],
                              backing: .buffered, defer: false)
        window.title = "Aether Orb Rush · MetalFX · WASD and arrow keys"
        window.contentView = preview
        window.center()
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(preview)
        self.window = window
        if !smoke { NSApp.activate(ignoringOtherApps: true) }
        preview.delegate = self
        if smoke {
            DispatchQueue.main.asyncAfter(deadline: .now() + 15) {
                FileHandle.standardError.write(Data("Timed out waiting for a presented Metal drawable\n".utf8))
                exit(1)
            }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {}

    func draw(in view: MTKView) {
        guard let drawable = view.currentDrawable else { return }
        let now = CACurrentMediaTime()
        let delta = min(Float(now - lastFrame), 0.05)
        lastFrame = now
        let keys = preview.pressed
        if keys.contains(123) { camera.yaw += delta }
        if keys.contains(124) { camera.yaw -= delta }
        if keys.contains(125) { camera.pitch = max(-1.4, camera.pitch - delta) }
        if keys.contains(126) { camera.pitch = min(1.4, camera.pitch + delta) }
        let forward: Float = (keys.contains(13) ? 1 : 0) - (keys.contains(1) ? 1 : 0)
        let sideways: Float = (keys.contains(2) ? 1 : 0) - (keys.contains(0) ? 1 : 0)
        let speed = 6 * delta
        camera.x += (sideways * cos(camera.yaw) - forward * sin(camera.yaw)) * speed
        camera.z -= (sideways * sin(camera.yaw) + forward * cos(camera.yaw)) * speed
        if smoke { camera.x += 0.12 }
        let command = renderer.encode(camera: camera, target: drawable.texture)
        frames += 1
        if smoke && frames == 4 {
            drawable.addPresentedHandler { shown in
                let time = shown.presentedTime
                print("MTKView presented Orb Rush at \(time)")
                exit(time > 0 ? 0 : 1)
            }
        }
        command.present(drawable)
        command.commit()
        command.waitUntilCompleted()
        if command.status != .completed {
            fatalError("Metal presentation command failed: \(String(describing: command.error))")
        }
    }
}

@main
struct OrbRush {
    @MainActor
    static func main() throws {
        let arguments = CommandLine.arguments
        guard arguments.count == 4 else {
            print("Usage: AetherMetalOrbRush scene.json Scene.metal <capture.png | --window | --window-smoke>")
            exit(2)
        }
        let scene = try JSONDecoder().decode(Scene.self, from: Data(contentsOf: URL(fileURLWithPath: arguments[1])))
        guard scene.name == "agent_demo", scene.objects.contains(where: { $0.tags.contains("goal") }),
              scene.objects.contains(where: { $0.tags.contains("player") }) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        let shader = try String(contentsOfFile: arguments[2], encoding: .utf8)
        let renderer = try OrbRushRenderer(scene: scene, shader: shader)
        if arguments[3] == "--window" || arguments[3] == "--window-smoke" {
            let application = NSApplication.shared
            application.setActivationPolicy(.regular)
            let preview = WindowPreview(renderer: renderer, smoke: arguments[3] == "--window-smoke")
            application.delegate = preview
            withExtendedLifetime(preview) { application.run() }
        } else {
            try capture(renderer, to: URL(fileURLWithPath: arguments[3]))
        }
    }
}
