import KithKit
import SafariServices
import SwiftUI

/// Links in a post's line and the link card. Pure parts first (tested without UIKit), then the opener.
enum FeedLinks {
    enum Segment: Equatable {
        case text(String)
        case link(label: String, url: URL, bare: Bool)
    }

    /// Longest a bare URL is shown before the cut.
    static let shownLimit = 32

    // A markdown link or a bare https URL. http and other schemes stay text.
    private static let pattern = try? NSRegularExpression(
        pattern: #"\[([^\]\n]+)\]\((https://[^)\s]+)\)|(https://[^\s<>\[\]()]+)"#)

    /// The line split into plain text and links, in order. Trailing punctuation stays out of a bare URL.
    static func segments(_ line: String) -> [Segment] {
        guard line.contains("https://"), let pattern else { return [.text(line)] }
        let ns = line as NSString
        var out: [Segment] = []
        var cursor = 0
        for m in pattern.matches(in: line, range: NSRange(location: 0, length: ns.length)) {
            var range = m.range
            let label = m.range(at: 1).location == NSNotFound ? nil : ns.substring(with: m.range(at: 1))
            var urlText = m.range(at: 2).location == NSNotFound ? "" : ns.substring(with: m.range(at: 2))
            if label == nil {
                urlText = ns.substring(with: m.range(at: 3))
                while let last = urlText.last, ".,;:!?'\"".contains(last) { urlText.removeLast() }
                range.length = (urlText as NSString).length
            }
            guard let url = URL(string: urlText), url.host() != nil else { continue }
            if range.location > cursor { out.append(.text(ns.substring(with: NSRange(location: cursor, length: range.location - cursor)))) }
            out.append(.link(label: label ?? shorten(urlText), url: url, bare: label == nil))
            cursor = range.location + range.length
        }
        if cursor < ns.length { out.append(.text(ns.substring(from: cursor))) }
        return out.isEmpty ? [.text(line)] : out
    }

    /// Host and path without the scheme, "www." or query, cut to 32 characters with "…".
    static func shorten(_ urlText: String) -> String {
        var s = urlText
        if let r = s.range(of: "://") { s = String(s[r.upperBound...]) }
        if s.hasPrefix("www.") { s = String(s.dropFirst(4)) }
        if let q = s.firstIndex(where: { $0 == "?" || $0 == "#" }) { s = String(s[..<q]) }
        while s.hasSuffix("/") { s.removeLast() }
        return s.count > shownLimit ? String(s.prefix(shownLimit)) + "…" : s
    }

    /// The line as styled text: links in the line's own colour with a 1 pt faint underline. No accent.
    static func attributed(_ line: String) -> AttributedString {
        var out = AttributedString()
        for segment in segments(line) {
            switch segment {
            case let .text(t): out += AttributedString(t)
            case let .link(label, url, _):
                var run = AttributedString(label)
                run.link = url
                run.underlineStyle = Text.LineStyle(pattern: .solid, color: Palette.faint)
                out += run
            }
        }
        return out
    }

    /// "Claude artifact" or the domain, for the link card's caption.
    static func caption(_ url: URL) -> String {
        isClaude(url) ? "Claude artifact" : shorten(url.host() ?? url.absoluteString)
    }

    static func isClaude(_ url: URL) -> Bool {
        let host = url.host()?.lowercased() ?? ""
        return host == "claude.ai" || host.hasSuffix(".claude.ai")
    }
}

/// Where a tapped link goes.
enum FeedLinkRoute: Equatable {
    case kith, app, safariApp, inApp

    /// The link rule: a Kith link opens in Kith; a link an installed app claims opens that app; claude.ai without the
    /// Claude app opens the Safari app (the artifact needs Safari's sign-in); anything else opens in the app's own
    /// Safari sheet.
    static func decide(_ url: URL, isKith: Bool, appClaims: Bool) -> FeedLinkRoute {
        if isKith { return .kith }
        if appClaims { return .app }
        return FeedLinks.isClaude(url) ? .safariApp : .inApp
    }
}

@MainActor
enum FeedLinkOpener {
    private static var busy = false

    /// `isKith`: the link is one Kith opens itself (kithbot.app, a page file of the post); `openInKith` does that.
    static func open(_ url: URL, openInKith: ((URL) -> Void)? = nil) {
        guard !busy else { return } // a double tap makes one sheet
        busy = true
        let isKith = openInKith != nil && url.host()?.lowercased() == "kithbot.app"
        if isKith { openInKith?(url); busy = false; return }
        UIApplication.shared.open(url, options: [.universalLinksOnly: true]) { claimed in
            Task { @MainActor in
                switch FeedLinkRoute.decide(url, isKith: false, appClaims: claimed) {
                case .safariApp: UIApplication.shared.open(url); busy = false
                case .inApp: present(url)
                case .app, .kith: busy = false
                }
            }
        }
    }

    private static func present(_ url: URL) {
        guard ["https", "http"].contains(url.scheme?.lowercased() ?? ""), let top = topController() else { busy = false; return }
        let safari = SFSafariViewController(url: url)
        safari.preferredControlTintColor = UIColor(Palette.ink)
        safari.dismissButtonStyle = .done
        top.present(safari, animated: true) { busy = false }
    }

    private static func topController() -> UIViewController? {
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first { $0.activationState == .foregroundActive }
        var top = scene?.keyWindow?.rootViewController
        while let next = top?.presentedViewController { top = next }
        return top
    }
}
