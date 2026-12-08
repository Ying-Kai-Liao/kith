import Foundation
import UIKit

/// A diagram a page asked to open full screen.
struct PageDiagram: Identifiable, Equatable {
    let id = UUID()
    let title: String
    let svg: String
    /// The diagram was drawn for a dark ground.
    let dark: Bool
}

/// A link a page's reader opens in Safari.
struct PageLink: Identifiable, Equatable {
    let url: URL
    var id: String { url.absoluteString }
}

/// What a page tells the app through `window.webkit.messageHandlers.kithPage` (page-host.js sends both).
enum PageHostMessage: Equatable {
    case ready(ground: String?, dark: Bool)
    case openDiagram(PageDiagram)

    /// A page is untrusted: anything that isn't the exact shape, or is oversized, is dropped.
    static let maxSVG = 6_000_000

    static func parse(_ body: Any) -> PageHostMessage? {
        guard let message = body as? [String: Any], let type = message["type"] as? String else { return nil }
        switch type {
        case "ready":
            return .ready(ground: message["ground"] as? String, dark: message["dark"] as? Bool ?? false)
        case "openDiagram":
            guard let svg = message["svg"] as? String, !svg.isEmpty, svg.utf8.count <= maxSVG else { return nil }
            return .openDiagram(PageDiagram(title: String((message["title"] as? String ?? "Diagram").prefix(200)), svg: svg,
                                            dark: message["dark"] as? Bool ?? false))
        default: return nil
        }
    }
}

/// Where a navigation in the page's web view may go.
enum PageNavigationPolicy {
    enum Decision: Equatable { case allow, cancel, openExternally }

    /// - `about:` is allowed (blank frames); `kith-page` only for this page's own id, so a page can't load another page
    ///   or anything of the app's; a tapped http(s) link opens in Safari, other http(s) loads (a frame, a redirect)
    ///   stay as before; everything else (tel:, file:, data:, javascript:) is refused.
    static func decide(_ url: URL?, linkActivated: Bool, pageId: String) -> Decision {
        guard let scheme = url?.scheme?.lowercased() else { return .cancel }
        switch scheme {
        case "about": return .allow
        case PageHostPrelude.scheme: return url?.host?.lowercased() == pageId.lowercased() ? .allow : .cancel
        case "http", "https": return linkActivated ? .openExternally : .allow
        default: return .cancel
        }
    }
}

/// A CSS colour a page reports (`rgb(...)` or `rgba(...)`) as a UIColor.
enum PageGround {
    static func color(_ css: String?) -> UIColor? {
        guard let css, css.hasPrefix("rgb") else { return nil }
        let numbers = css.split(whereSeparator: { !"0123456789.".contains($0) }).compactMap { Double($0) }
        guard numbers.count >= 3, numbers.prefix(3).allSatisfy({ $0 >= 0 && $0 <= 255 }) else { return nil }
        let alpha = numbers.count > 3 ? numbers[3] : 1
        guard alpha > 0 else { return nil }
        return UIColor(red: numbers[0] / 255, green: numbers[1] / 255, blue: numbers[2] / 255, alpha: 1)
    }
}
