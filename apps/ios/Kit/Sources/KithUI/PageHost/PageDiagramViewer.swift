import KithKit
import SwiftUI
import WebKit

/// A page's diagram, full screen: opens fitted, pinch 1 to 6 times, double tap 2.5 times and back to fit, swipe down
/// to close, any rotation. Chrome is a close button and the title (the designer's spec, section 4). The ground is the
/// diagram's own (a light page's diagram stays on white in a dark app).
struct PageDiagramViewer: View {
    let diagram: PageDiagram
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Button { dismiss() } label: {
                    Image(systemName: "xmark").font(.system(size: 14, weight: .semibold)).foregroundStyle(Palette.ink)
                        .frame(width: 32, height: 32).background(Palette.surface, in: Circle())
                }
                .accessibilityLabel("Close")
                Text(diagram.title).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink)
                    .lineLimit(1).frame(maxWidth: .infinity)
                // Balances the close button so the title is centred.
                Color.clear.frame(width: 32, height: 32)
            }
            .padding(.horizontal, 12).padding(.vertical, 8)
            DiagramWebView(diagram: diagram, onClose: { dismiss() })
        }
        .background(Palette.background.ignoresSafeArea())
        .preferredColorScheme(diagram.dark ? .dark : .light)
    }
}

/// The picture: the svg alone in a web view that can zoom. Script is off and nothing loads, so whatever svg a page
/// sends can only be drawn.
private struct DiagramWebView: UIViewRepresentable {
    let diagram: PageDiagram
    let onClose: () -> Void

    static let maxZoom: CGFloat = 6
    static let doubleTapZoom: CGFloat = 2.5

    func makeCoordinator() -> Coordinator { Coordinator(onClose: onClose) }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        config.ignoresViewportScaleLimits = true
        let ground = UIColor(Palette.background)
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        view.isOpaque = true
        // Hidden until the svg has loaded (see PageWebView): no white frame on a slow first paint.
        view.alpha = 0
        view.backgroundColor = ground
        view.scrollView.backgroundColor = ground
        view.scrollView.minimumZoomScale = 1
        view.scrollView.maximumZoomScale = Self.maxZoom
        view.scrollView.bouncesZoom = true
        context.coordinator.attach(to: view)
        view.loadHTMLString(Self.html(diagram), baseURL: nil)
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {}

    /// The svg fills the viewport (its viewBox keeps the shape, so it sits whole in the middle), and the viewport is
    /// what zooms. The ground is the one the diagram was drawn for.
    static func html(_ diagram: PageDiagram) -> String {
        let ground = diagram.dark ? "#14161B" : "#FFFFFF"
        return """
        <!doctype html><meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1, minimum-scale=1, maximum-scale=\(Int(maxZoom)), viewport-fit=cover">
        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
        <style>html,body{margin:0;height:100%;background:\(ground)}svg{display:block;width:100vw;height:100vh;max-width:none!important}</style>
        \(diagram.svg)
        """
    }

    final class Coordinator: NSObject, WKNavigationDelegate, UIGestureRecognizerDelegate {
        let onClose: () -> Void
        private weak var view: WKWebView?

        init(onClose: @escaping () -> Void) { self.onClose = onClose }

        func attach(to view: WKWebView) {
            self.view = view
            let double = UITapGestureRecognizer(target: self, action: #selector(doubleTap(_:)))
            double.numberOfTapsRequired = 2
            double.delegate = self
            view.addGestureRecognizer(double)
            let pan = UIPanGestureRecognizer(target: self, action: #selector(pan(_:)))
            pan.delegate = self
            view.addGestureRecognizer(pan)
        }

        @objc private func doubleTap(_ gesture: UITapGestureRecognizer) {
            guard let scroll = view?.scrollView else { return }
            if scroll.zoomScale > 1.05 {
                scroll.setZoomScale(1, animated: true)
            } else {
                let point = gesture.location(in: scroll)
                let size = CGSize(width: scroll.bounds.width / DiagramWebView.doubleTapZoom, height: scroll.bounds.height / DiagramWebView.doubleTapZoom)
                scroll.zoom(to: CGRect(x: point.x - size.width / 2, y: point.y - size.height / 2, width: size.width, height: size.height), animated: true)
            }
        }

        /// A firm downward drag at fit closes; zoomed in, a drag moves the picture instead.
        @objc private func pan(_ gesture: UIPanGestureRecognizer) {
            guard gesture.state == .ended, let scroll = view?.scrollView, scroll.zoomScale <= 1.05 else { return }
            let move = gesture.translation(in: scroll), speed = gesture.velocity(in: scroll)
            if move.y > 100, speed.y > 0, abs(move.x) < move.y * 0.8 { onClose() }
        }

        func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }

        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
            // The picture itself, and nothing a link in it could reach.
            action.request.url?.scheme == "about" || action.navigationType == .other ? .allow : .cancel
        }

        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { show(webView) }
        func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { show(webView) }

        private func show(_ webView: WKWebView) {
            guard webView.alpha < 1 else { return }
            UIView.animate(withDuration: 0.12) { webView.alpha = 1 }
        }

        /// WebKit has its own double-tap zoom; ours replaces it so the two don't fight.
        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            show(webView)
            func walk(_ view: UIView) {
                for case let tap as UITapGestureRecognizer in view.gestureRecognizers ?? [] where tap.numberOfTapsRequired == 2 && tap.delegate !== self {
                    tap.isEnabled = false
                }
                view.subviews.forEach(walk)
            }
            walk(webView.scrollView)
        }
    }
}
