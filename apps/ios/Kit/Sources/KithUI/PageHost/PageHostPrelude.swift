import Foundation
import KithKit

/// What the host puts in front of an agent's page (the designer's spec, section 1). Fragments and full documents get
/// the same prelude: the doctype ends quirks mode, the viewport makes the page lay out at the phone's width, the CSS
/// is the host's default (all in `@layer kith`, so the page's own rules win), and the scripts draw diagrams.
enum PageHostPrelude {
    static let scheme = "kith-page"
    static let hostName = "host"

    static func prelude(css: String) -> String {
        "<!doctype html><meta charset=\"utf-8\">"
            + "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">"
            + "<style id=\"kith-base\">\(css)</style>"
            + script("mermaid.min.js") + script("page-host.js")
    }

    /// The page as the web view receives it. `.md` files become a small document around the markdown; anything else
    /// is the page's own bytes after the prelude.
    static func compose(fileName: String, text: String, css: String) -> String {
        guard ArtifactLinks.isMarkdownFile(fileName) else { return prelude(css: css) + text }
        return prelude(css: css) + script("marked.min.js") + script("highlight.min.js")
            + "<title>\(escapeHTML(fileName))</title><body><script type=\"text/markdown\" id=\"kith-md\">"
            + escapeForScript(text) + "</script>"
    }

    /// The md sits in a script element, so `</script` would end it and `<!--` could swallow its end. page-host.js
    /// undoes both. Case-insensitive, as the parser is.
    static func escapeForScript(_ text: String) -> String {
        text.replacingOccurrences(of: "</script", with: "<\\/script", options: .caseInsensitive)
            .replacingOccurrences(of: "<!--", with: "<\\!--")
    }

    static func escapeHTML(_ text: String) -> String {
        text.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;").replacingOccurrences(of: "\"", with: "&quot;")
    }

    private static func script(_ name: String) -> String { "<script src=\"\(scheme)://\(hostName)/\(name)\"></script>" }

    /// The bytes as text: UTF-8, else Latin-1 (what a page without a charset most likely is).
    static func text(from data: Data) -> String? {
        String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1)
    }
}
