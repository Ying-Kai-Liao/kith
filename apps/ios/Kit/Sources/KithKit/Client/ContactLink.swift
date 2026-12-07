import Foundation

/// A contact code link: the page link `https://kithbot.app/p/<code>` (what My code's QR and Share my link carry) or
/// `kith://contact?code=<code>` (the page's Open in Kith button). The code is 22 base64url characters; nothing else in
/// the URL (query, fragment) is read, and it is never a secret: it grants no access, only the right to add.
public enum ContactLink {
    /// Letters, digits, `_` and `-`, exactly 22. Checked by hand: a regex `$` also matches before a trailing newline.
    public static func isCode(_ s: String) -> Bool {
        s.utf8.count == 22 && s.utf8.allSatisfy {
            ($0 >= 0x30 && $0 <= 0x39) || ($0 >= 0x41 && $0 <= 0x5A) || ($0 >= 0x61 && $0 <= 0x7A) || $0 == 0x5F || $0 == 0x2D
        }
    }

    /// Whether `url` is shaped like a page link (`https://<host>/p/...`), valid or not: it is a contact link, never an invite.
    public static func isPageLink(_ url: URL) -> Bool {
        url.scheme?.lowercased() == "https" && (url.path == "/p" || url.path.hasPrefix("/p/"))
    }

    /// The code of `url`, or nil when it is not a contact link or the code is odd. The page link must be on kithbot.app.
    public static func code(in url: URL, scheme: String) -> String? {
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false), let urlScheme = url.scheme?.lowercased() else { return nil }
        let code: String
        if urlScheme == "https" {
            guard url.host()?.lowercased() == "kithbot.app" else { return nil }
            let path = parts.path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
            guard path.count == 3 || (path.count == 4 && path[3].isEmpty), path[0].isEmpty, path[1] == "p" else { return nil }
            code = path[2]
        } else {
            guard urlScheme == scheme.lowercased(), url.host()?.lowercased() == "contact",
                  let value = parts.queryItems?.first(where: { $0.name == "code" })?.value else { return nil }
            code = value
        }
        return isCode(code) ? code : nil
    }

    /// A pasted link: trimmed text that is an `https://kithbot.app/p/<code>` link, or nil for anything else.
    /// Stricter than opening a link from outside, since the clipboard can hold any URL.
    public static func pasted(_ text: String) -> URL? {
        guard let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
              isPageLink(url), code(in: url, scheme: "") != nil else { return nil }
        return url
    }
}
