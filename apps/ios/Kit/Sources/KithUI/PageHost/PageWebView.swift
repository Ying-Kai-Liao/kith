import KithKit
import SafariServices
import SwiftUI
import WebKit

/// The page itself: an agent's html or markdown in a web view that is a page host. It loads from `kith-page://`
/// (see PageHostScheme), so the page gets a viewport, the host's default CSS and the bundled mermaid. Script runs; the
/// data store is not kept; pinch zoom ignores a page's own scale limits. The page can tell the app only what
/// `PageHostMessage` allows, and can go only where `PageNavigationPolicy` says.
struct PageWebView: UIViewRepresentable {
    let page: PageHostPage
    let onOpenLink: (URL) -> Void
    let onOpenDiagram: (PageDiagram) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(page: page, onOpenLink: onOpenLink, onOpenDiagram: onOpenDiagram) }

    func makeUIView(context: Context) -> WKWebView {
        let coordinator = context.coordinator
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.ignoresViewportScaleLimits = true
        config.setURLSchemeHandler(PageHostScheme(page: page), forURLScheme: PageHostPrelude.scheme)
        config.userContentController.add(coordinator, name: "kithPage")
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = coordinator
        view.uiDelegate = coordinator
        view.scrollView.minimumZoomScale = 1
        view.scrollView.maximumZoomScale = 5
        view.scrollView.bouncesZoom = true
        // Opaque on the app's ground until the page says its own (`ready`): no band in dark mode. Hidden until the page
        // has run (`ready`) or finished (didFinish / a failure): an opaque web view is white until its first paint, which
        // a slow first load (a cold simulator) can leave on screen, and the app ground behind it shows meanwhile.
        let ground = UIColor(Palette.background)
        view.isOpaque = true
        view.alpha = 0
        view.backgroundColor = ground
        view.scrollView.backgroundColor = ground
        view.underPageBackgroundColor = ground
        coordinator.view = view
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        context.coordinator.onOpenLink = onOpenLink
        context.coordinator.onOpenDiagram = onOpenDiagram
        context.coordinator.loadOnce(in: view)
    }

    static func dismantleUIView(_ view: WKWebView, coordinator: Coordinator) {
        view.configuration.userContentController.removeScriptMessageHandler(forName: "kithPage")
        view.navigationDelegate = nil
        view.uiDelegate = nil
        view.stopLoading()
    }

    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
        let page: PageHostPage
        var onOpenLink: (URL) -> Void
        var onOpenDiagram: (PageDiagram) -> Void
        weak var view: WKWebView?
        private var started = false
        private var revealed = false

        init(page: PageHostPage, onOpenLink: @escaping (URL) -> Void, onOpenDiagram: @escaping (PageDiagram) -> Void) {
            self.page = page
            self.onOpenLink = onOpenLink
            self.onOpenDiagram = onOpenDiagram
        }

        /// The page loads once per web view (a new page is a new view); the rule list that blocks a page's own CDN
        /// mermaid is added first, so the bundled one is the one that runs.
        func loadOnce(in view: WKWebView) {
            guard !started else { return }
            started = true
            Task { @MainActor [weak view, page] in
                let began = Date()
                if let rules = await PageHostRules.list() { view?.configuration.userContentController.add(rules) }
                NSLog("kith page host: rule list ready after %.2fs", Date().timeIntervalSince(began))
                view?.load(URLRequest(url: page.url))
            }
        }

        /// Shows the web view, once; later calls (a second `ready`, didFinish after it) do nothing.
        private func reveal() {
            guard !revealed, let view else { return }
            revealed = true
            UIView.animate(withDuration: 0.12) { view.alpha = 1 }
        }

        // MARK: bridge

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            // Only the page's own frame: an iframe in it has no say.
            guard message.frameInfo.isMainFrame, let parsed = PageHostMessage.parse(message.body) else { return }
            switch parsed {
            case let .ready(ground, _):
                guard let color = PageGround.color(ground), let view else { return }
                view.backgroundColor = color
                view.scrollView.backgroundColor = color
                view.underPageBackgroundColor = color
                reveal()
            case let .openDiagram(diagram):
                onOpenDiagram(diagram)
            }
        }

        /// The fallback for a page whose script never says `ready`, and for a load that fails: show the view anyway.
        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            reveal()
            #if DEBUG
            openDemoDiagram(in: webView)
            #endif
        }

        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { reveal() }

        func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { reveal() }

        #if DEBUG
        /// The Screens demo opens the first diagram once it has drawn, so the viewer can be shot.
        private func openDemoDiagram(in webView: WKWebView) {
            guard PageHostDemo.opensDiagram else { return }
            Task { @MainActor [weak webView] in
                _ = try? await webView?.callAsyncJavaScript("""
                    for (let i = 0; i < 100; i++) {
                      const b = document.querySelector('.kith-diagram .kd-open')
                      if (b) { b.click(); return true }
                      await new Promise(r => setTimeout(r, 300))
                    }
                    return false
                    """, contentWorld: .page)
            }
        }
        #endif

        // MARK: navigation

        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
            switch PageNavigationPolicy.decide(action.request.url, linkActivated: action.navigationType == .linkActivated, pageId: page.id) {
            case .allow: return .allow
            case .cancel: return .cancel
            case .openExternally:
                if let url = action.request.url { onOpenLink(url) }
                return .cancel
            }
        }

        /// A link meant for a new window (target=_blank) opens like any other link tap.
        func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                     for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            if action.targetFrame == nil,
               PageNavigationPolicy.decide(action.request.url, linkActivated: true, pageId: page.id) == .openExternally,
               let url = action.request.url {
                onOpenLink(url)
            }
            return nil
        }
    }
}

/// The content rule list for a page's web view. A page may load only kith-page:, https:, wss:, data: and blob:, and
/// not from this device or its network: plain http and ws are blocked, and so are https and wss to localhost, `.local`
/// and loopback, private and link-local addresses. A page's own copy of mermaid from a CDN is blocked too, so the
/// bundled one is the only one: offline, themed, and the page's `mermaid.initialize` / `run` calls reach it.
/// Regexes only, one pattern per rule (WebKit's url-filter has no alternation).
@MainActor
enum PageHostRules {
    static let mermaidCDN = #"mermaid(@[0-9.]+)?/dist/mermaid(\.esm)?(\.min)?\.m?js"#
    /// Hosts that mean "this device or its network", after `https://` or `wss://`.
    static let privateHosts = [
        #"localhost[:/?#]"#, #"localhost$"#, #"127\."#, #"10\."#, #"192\.168\."#, #"169\.254\."#, #"0\.0\.0\.0"#, #"\[::"#, #"\[f[cd]"#, #"\[fe[89ab]"#,
        #"172\.1[6-9]\."#, #"172\.2[0-9]\."#, #"172\.3[01]\."#, #"[^/:?#]*\.local[:/?#]"#, #"[^/:?#]*\.local$"#,
    ]

    /// Every url-filter, in order.
    static var patterns: [String] {
        var all = [mermaidCDN, "^http://", "^ws://"]
        for scheme in ["https", "wss"] { all += privateHosts.map { "^\(scheme)://" + $0 } }
        return all
    }

    static var json: String {
        let rules = patterns.map { ["trigger": ["url-filter": $0], "action": ["type": "block"]] }
        return (try? JSONSerialization.data(withJSONObject: rules)).flatMap { String(data: $0, encoding: .utf8) } ?? "[]"
    }

    private static var compiling: Task<WKContentRuleList?, Never>?

    /// One compile for the whole app; `prewarm` starts it at launch so a first page does not wait for a cold compile.
    static func list() async -> WKContentRuleList? {
        if compiling == nil {
            compiling = Task { @MainActor in
                try? await WKContentRuleListStore.default().compileContentRuleList(
                    forIdentifier: "kith-page-host-net-v1", encodedContentRuleList: json)
            }
        }
        let list = await compiling?.value
        if list == nil { compiling = nil }  // a failed compile is tried again by the next page
        return list
    }

    static func prewarm() { Task { _ = await list() } }
}

/// Safari for a tapped http(s) link: the page's web view never leaves the page.
struct SafariView: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> SFSafariViewController { SFSafariViewController(url: url) }
    func updateUIViewController(_ controller: SFSafariViewController, context: Context) {}
}

/// Called once at app start: the rule list compiles while the person is still on the home screen.
public enum PageHostStartup {
    @MainActor public static func prewarm() { PageHostRules.prewarm() }
}
