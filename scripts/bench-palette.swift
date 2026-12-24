// Loads the palette rendering benchmark in a WKWebView, the engine the macOS
// app renders with, and prints what the page reports. Run it through
// `scripts/bench-palette.sh`.

import AppKit
import WebKit

final class Runner: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        let line = String(describing: message.body)
        print(line)
        fflush(stdout)
        if line == "done" { exit(0) }
        if line.hasPrefix("failed:") { exit(1) }
    }

    func webView(_: WKWebView, didFailProvisionalNavigation _: WKNavigation!, withError error: Error) {
        fputs("could not load the benchmark page: \(error.localizedDescription)\n", stderr)
        exit(1)
    }
}

guard CommandLine.arguments.count == 2, let url = URL(string: CommandLine.arguments[1]) else {
    fputs("usage: bench-palette <url>\n", stderr)
    exit(2)
}

let app = NSApplication.shared
// No Dock icon and no focus change: the run must not disturb the desktop.
app.setActivationPolicy(.accessory)
let activity = ProcessInfo.processInfo.beginActivity(
    options: [.userInitiated, .latencyCritical], reason: "palette benchmark")

let runner = Runner()
let configuration = WKWebViewConfiguration()
configuration.websiteDataStore = .nonPersistent()
configuration.userContentController.add(runner, name: "bench")

let frame = NSRect(x: 0, y: 0, width: 780, height: 520)
let webView = WKWebView(frame: frame, configuration: configuration)
webView.navigationDelegate = runner

// On screen, because WebKit throttles timers and rendering in hidden pages.
let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
window.title = "Nagori palette benchmark"
window.contentView = webView
window.orderFrontRegardless()
webView.load(URLRequest(url: url))

DispatchQueue.main.asyncAfter(deadline: .now() + 600) {
    fputs("benchmark timed out\n", stderr)
    exit(1)
}
withExtendedLifetime(activity) { app.run() }
