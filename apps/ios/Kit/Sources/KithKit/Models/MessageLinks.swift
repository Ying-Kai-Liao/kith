import Foundation

/// What counts as a web link in a message. The Mac and web follow the same cases (apps/desktop/src/shared/link-cases.json,
/// read by both apps' tests; their rule is shared/links.ts). Only http and https ever come out, and what is drawn is
/// always the address as typed.
public enum MessageLinks {
    public struct Link: Equatable, Sendable {
        public var range: Range<String.Index>
        /// The address as typed: what is shown and copied.
        public var text: String
        /// What opens: http or https, the scheme in lower case.
        public var url: URL
    }

    // An address ends at a space, a quote, an angle bracket, a backtick or Chinese punctuation.
    private static let address = try! NSRegularExpression(pattern: #"(?:https?://|www\.)[^\s<>"`、。！？，：；（）【】《》「」『』“”]*"#,
                                                          options: .caseInsensitive)

    public static func find(_ source: String) -> [Link] {
        // Nearly every message has none; skip the scan.
        guard source.range(of: "://") != nil || source.range(of: "www.", options: .caseInsensitive) != nil else { return [] }
        var out: [Link] = []
        for match in address.matches(in: source, range: NSRange(source.startIndex..., in: source)) {
            guard let found = Range(match.range, in: source) else { continue }
            let www = source[found].prefix(4).lowercased() == "www."
            // Not the middle of a word ("awww.so") and, for a bare "www.", not the tail of an email or a path.
            if found.lowerBound > source.startIndex {
                let before = source.unicodeScalars[source.unicodeScalars.index(before: found.lowerBound)]
                if before.isASCII, CharacterSet.alphanumerics.contains(before) || (www ? "_.@/-" : "_").unicodeScalars.contains(before) { continue }
            }
            let text = trimmed(String(source[found]))
            // Something has to follow the prefix: "https://" or "www." on its own is just words.
            let rest = text.dropFirst(www ? 4 : text.lowercased().hasPrefix("https://") ? 8 : 7)
            guard let first = rest.first, first.isLetter || first.isNumber || first == "[" else { continue }
            var href = www ? "https://" + text : text
            if !www, let colon = href.firstIndex(of: ":") { href = href[..<colon].lowercased() + href[colon...] }
            guard let url = URL(string: href) else { continue }
            out.append(Link(range: found.lowerBound ..< source.index(found.lowerBound, offsetBy: text.count), text: text, url: url))
        }
        return out
    }

    /// Whether a link written some other way (Markdown's `[words](address)`) may be one: a web or mail address, behind
    /// words a reader can see. Mail only this way: `find` leaves a bare address as text.
    public static func allowed(_ url: URL, label: String) -> Bool {
        guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" || scheme == "mailto" else { return false }
        return label.unicodeScalars.contains { scalar in
            !scalar.properties.isWhitespace && !scalar.properties.isDefaultIgnorableCodePoint
                && scalar.properties.generalCategory != .control
        }
    }

    /// Sentence punctuation at the end stays outside, and so does a closing bracket the address didn't open.
    private static func trimmed(_ address: String) -> String {
        // How many more of each bracket close than open in what is left: counted once, then kept while trimming.
        var extra: [Character: Int] = [:]
        for c in address {
            switch c {
            case ")", "]", "}": extra[c, default: 0] += 1
            case "(": extra[")", default: 0] -= 1
            case "[": extra["]", default: 0] -= 1
            case "{": extra["}", default: 0] -= 1
            default: break
            }
        }
        var out = Substring(address)
        while let last = out.last {
            if let more = extra[last], more > 0 {
                extra[last] = more - 1
            } else if !".,;:!?'’".contains(last) {
                break
            }
            out.removeLast()
        }
        return String(out)
    }
}
