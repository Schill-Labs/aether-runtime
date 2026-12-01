import Foundation
import MetalKit
import QuartzCore
import UIKit

@main
@MainActor
final class OrbRushApp: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication, configurationForConnecting connecting: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: connecting.role)
        configuration.delegateClass = OrbRushSceneDelegate.self
        return configuration
    }
}

@MainActor
final class OrbRushSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = OrbRushController()
        window.makeKeyAndVisible()
        self.window = window
    }
}

@MainActor
private final class OrbRushController: UIViewController, MTKViewDelegate {
    private let display = MTKView()
    private let status = UILabel()
    private let smoke = CommandLine.arguments.contains("--smoke")
    private let controls = UIStackView()
    private var renderer: OrbRushRenderer?
    private var game: NativeOrbRush?
    private var initial: LiveFrame?
    private var forward: UIButton?
    private var keys: UInt8 = 0
    private var look = SIMD2<Float>.zero
    private var lastFrame = CACurrentMediaTime()
    private var frames = 0
    private var reportedWin = false

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        display.translatesAutoresizingMaskIntoConstraints = false
        display.autoResizeDrawable = false
        display.colorPixelFormat = .bgra8Unorm
        display.preferredFramesPerSecond = 60
        display.addGestureRecognizer(UIPanGestureRecognizer(target: self, action: #selector(lookAround(_:))))
        view.addSubview(display)

        status.translatesAutoresizingMaskIntoConstraints = false
        status.font = .monospacedDigitSystemFont(ofSize: 16, weight: .semibold)
        status.textColor = .white
        status.text = "Orb Rush"
        status.accessibilityIdentifier = "orb-rush-status"
        view.addSubview(status)

        controls.translatesAutoresizingMaskIntoConstraints = false
        controls.spacing = 10
        controls.distribution = .fillEqually
        for (index, action) in [("↑", "Move forward"), ("←", "Move left"),
                                ("↓", "Move back"), ("→", "Move right")].enumerated() {
            var configuration = UIButton.Configuration.filled()
            configuration.title = action.0
            configuration.baseBackgroundColor = UIColor(red: 0.0, green: 0.38, blue: 0.35, alpha: 0.92)
            configuration.baseForegroundColor = .white
            let button = UIButton(configuration: configuration)
            button.accessibilityLabel = action.1
            let bit = UInt8(1 << index)
            button.addAction(UIAction { [weak self] _ in self?.keys |= bit }, for: .touchDown)
            button.addAction(UIAction { [weak self] _ in self?.keys &= ~bit },
                             for: [.touchUpInside, .touchUpOutside, .touchCancel])
            controls.addArrangedSubview(button)
            if index == 0 { forward = button }
        }
        view.addSubview(controls)

        let safe = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            display.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            display.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            display.topAnchor.constraint(equalTo: view.topAnchor),
            display.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            status.topAnchor.constraint(equalTo: safe.topAnchor, constant: 12),
            status.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 16),
            controls.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 16),
            controls.bottomAnchor.constraint(equalTo: safe.bottomAnchor, constant: -12),
            controls.heightAnchor.constraint(equalToConstant: 52),
            controls.widthAnchor.constraint(equalToConstant: 246),
        ])
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        guard renderer == nil, display.bounds.width > 0, display.bounds.height > 0 else { return }
        do {
            let sceneFile = require(Bundle.main.url(forResource: "orb-rush-metal", withExtension: "json"),
                                    "Missing exported Orb Rush geometry")
            let shaderFile = require(Bundle.main.url(forResource: "Scene", withExtension: "metal"),
                                     "Missing Orb Rush shader")
            let scene = try JSONDecoder().decode(Scene.self, from: Data(contentsOf: sceneFile))
            let shader = try String(contentsOf: shaderFile, encoding: .utf8)
            let height = 720
            let width = Int((display.bounds.width / display.bounds.height) * CGFloat(height) / 2) * 2
            let game = try NativeOrbRush(scene: scene)
            let renderer = try OrbRushRenderer(scene: scene, shader: shader, width: width, height: height,
                                               allowNativeFallback: true)
            self.initial = try game.step()
            self.game = game
            self.renderer = renderer
            display.device = renderer.device
            display.drawableSize = CGSize(width: renderer.width, height: renderer.height)
            let backend = renderer.usesMetalFX ? "metalfx_temporal" : "native_resolution"
#if canImport(MetalFX)
            let frameworkAvailable = true
#else
            let frameworkAvailable = false
#endif
            NSLog("AETHER_IOS_RENDER os=%@ gpu=%@ MetalFXModule=%@ MetalFXSupported=%@ backend=%@ %dx%d->%dx%d scene=%@",
                  UIDevice.current.systemVersion, renderer.device.name, String(frameworkAvailable),
                  String(renderer.supportsMetalFX), backend,
                  renderer.renderWidth, renderer.renderHeight, renderer.width, renderer.height, renderer.scene.name)
            display.delegate = self
            if smoke { forward?.sendActions(for: .touchDown) }
        } catch {
            fatalError("Could not start native Orb Rush: \(error)")
        }
    }

    @objc private func lookAround(_ gesture: UIPanGestureRecognizer) {
        let offset = gesture.translation(in: display)
        look += SIMD2(Float(offset.x), Float(offset.y)) * Float(display.contentScaleFactor)
        gesture.setTranslation(.zero, in: display)
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {}

    func draw(in view: MTKView) {
        guard !reportedWin, let game, let renderer, let initial, let drawable = view.currentDrawable else { return }
        let now = CACurrentMediaTime()
        let delta = min(Float(now - lastFrame), 0.05)
        lastFrame = now
        let state: LiveFrame
        do {
            state = try game.step(keys: keys, seconds: delta, look: look)
        } catch {
            fatalError("Native Orb Rush step failed: \(error)")
        }
        look = .zero
        status.text = state.won ? "Orb Rush · Goal reached"
            : String(format: "Orb Rush · %.1f m to goal", state.distance)
        let command = renderer.encode(camera: state.camera, target: drawable.texture, live: state)
        frames += 1
        var winProof: String?
        if smoke && state.won {
            guard state.playerID == initial.playerID, state.goalID == initial.goalID,
                  state.distance <= 2.5, state.camera.z < initial.camera.z - 10,
                  let player = state.poses.values.first(where: { $0.id == state.playerID }),
                  abs(player.matrix.columns.3.z - state.camera.z) < 0.001 else {
                fatalError("Orb Rush win did not have the expected shared runtime pose")
            }
            reportedWin = true
            forward?.sendActions(for: .touchUpInside)
            winProof = "frames=\(frames) player=\(state.playerID) goal=\(state.goalID) distance=\(initial.distance)->\(state.distance) cameraZ=\(initial.camera.z)->\(state.camera.z)"
        }
        command.present(drawable)
        command.commit()
        command.waitUntilCompleted()
        if command.status != .completed {
            fatalError("Orb Rush render failed: \(String(describing: command.error))")
        }
        if let winProof { NSLog("AETHER_IOS_WIN shared Rust ToolRuntime; Metal command completed; %@", winProof) }
    }
}
