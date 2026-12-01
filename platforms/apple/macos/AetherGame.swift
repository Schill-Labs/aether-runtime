import AppKit
import UniformTypeIdentifiers
import WebKit

private let gameURL = URL(string: "aether-game://localhost/index.html")!

private func isGameURL(_ url: URL) -> Bool {
    url.scheme == gameURL.scheme && url.host == gameURL.host &&
        url.port == nil && url.user == nil && url.password == nil
}

@MainActor
private final class GameAssets: NSObject, WKURLSchemeHandler {
    private let root: URL

    init(root: URL) {
        self.root = root.resolvingSymlinksInPath()
    }

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url, isGameURL(url), task.request.httpMethod == "GET",
              let path = URLComponents(url: url, resolvingAgainstBaseURL: false)?
                .percentEncodedPath.removingPercentEncoding,
              !path.contains("\0"), !path.contains("\\") else {
            task.didFailWithError(URLError(.badURL))
            return
        }

        let parts = path.split(separator: "/")
        let file = root.appendingPathComponent(parts.isEmpty ? "index.html" : parts.joined(separator: "/"))
            .standardizedFileURL.resolvingSymlinksInPath()
        guard !parts.contains(".."), !parts.contains("."), file.path.hasPrefix(root.path + "/"),
              (try? file.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true,
              let data = try? Data(contentsOf: file, options: .mappedIfSafe) else {
            task.didFailWithError(URLError(.fileDoesNotExist))
            return
        }

        let ext = file.pathExtension.lowercased()
        let types = ["html": "text/html; charset=utf-8", "js": "text/javascript", "mjs": "text/javascript",
                     "css": "text/css", "json": "application/json", "wasm": "application/wasm"]
        let mime = types[ext] ?? UTType(filenameExtension: ext)?.preferredMIMEType ?? "application/octet-stream"
        let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: [
            "Content-Type": mime,
            "Content-Length": String(data.count),
        ])!
        task.didReceive(response)
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}

@MainActor
private final class GameApp: NSObject, NSApplicationDelegate, WKNavigationDelegate {
    private var window: NSWindow?
    private let smoke = CommandLine.arguments.contains("--smoke")

    func applicationDidFinishLaunching(_ notification: Notification) {
        let config = WKWebViewConfiguration()
        let root = Bundle.main.resourceURL!.appendingPathComponent("www", isDirectory: true)
        config.setURLSchemeHandler(GameAssets(root: root), forURLScheme: gameURL.scheme!)
        let webView = WKWebView(frame: .zero, configuration: config)
        webView.navigationDelegate = self

        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1120, height: 720),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable],
                              backing: .buffered, defer: false)
        self.window = window
        window.title = "Aether Game"
        window.contentView = webView
        window.center()
        window.makeKeyAndOrderFront(nil)
        if !smoke { NSApp.activate(ignoringOtherApps: true) }
        webView.load(URLRequest(url: gameURL))

        if smoke {
            DispatchQueue.main.asyncAfter(deadline: .now() + 30) {
                self.finishSmoke(message: "Timed out starting Orb Rush", passed: false)
            }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        guard let url = action.request.url, isGameURL(url) else { return .cancel }
        return .allow
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard smoke else { return }
        let check = """
            for (let i = 0; i < 100; i++) {
                const game = window.aether
                const view = game?.call('observe').data
                if (view?.scene === 'agent_demo' && view.draws > 0 && game.character.enabled) {
                    const goal = game.call('check_goal').data
                    if (!Number.isFinite(goal?.dist)) throw new Error('Orb Rush goal missing')
                    game.input.injectKey('KeyW', true)
                    game.stepSim(0.25)
                    game.input.injectKey('KeyW', false)
                    const moved = game.call('check_goal').data?.dist
                    if (!(moved < goal.dist)) throw new Error('Orb Rush player did not move toward the goal')
                    const wasm = await fetch('/wasm/physics.wasm')
                    if (!wasm.ok || wasm.headers.get('Content-Type') !== 'application/wasm' ||
                        !WebAssembly.validate(await wasm.arrayBuffer())) throw new Error('Invalid bundled WASM')
                    for (const url of ['/missing.txt', '/%2e%2e%2fInfo.plist', 'aether-game://other/index.html']) {
                        if (await fetch(url).then(r => r.ok, () => false)) throw new Error(`Unexpected asset: ${url}`)
                    }
                    return `Orb Rush rendered ${view.draws} draws, goal distance ${goal.dist} -> ${moved}, WASM valid`
                }
                await new Promise(resolve => setTimeout(resolve, 100))
            }
            throw new Error('Orb Rush did not start')
            """
        Task {
            do {
                let result = try await webView.callAsyncJavaScript(check, arguments: [:], in: nil, contentWorld: .page)
                guard let message = result as? String else {
                    self.finishSmoke(message: "Missing startup smoke result", passed: false)
                }
                self.finishSmoke(message: message, passed: true)
            } catch {
                self.finishSmoke(message: error.localizedDescription, passed: false)
            }
        }
    }

    private func finishSmoke(message: String, passed: Bool) -> Never {
        let stream = passed ? FileHandle.standardOutput : FileHandle.standardError
        stream.write(Data((message + "\n").utf8))
        exit(passed ? EXIT_SUCCESS : EXIT_FAILURE)
    }
}

@main
struct AetherGame {
    @MainActor
    static func main() {
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let menu = NSMenu()
        let appItem = NSMenuItem()
        appItem.submenu = NSMenu()
        appItem.submenu?.addItem(withTitle: "Quit Aether Game", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        menu.addItem(appItem)
        app.mainMenu = menu
        let delegate = GameApp()
        app.delegate = delegate
        withExtendedLifetime(delegate) { app.run() }
    }
}
