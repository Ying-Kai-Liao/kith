import Foundation

/// The roster's first nonempty line, matching desktop and terminal previews.
public enum MessagePreview {
    public static func text(_ text: String) -> String {
        // A reply's quote is not what was said: the row shows the reply itself.
        let first = ReplyQuoteText.split(text).body.components(separatedBy: .newlines)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .first { !$0.isEmpty } ?? ""
        return String(first.drop { "#>-* ".contains($0) })
            .replacingOccurrences(of: "**", with: "")
            .replacingOccurrences(of: "`", with: "")
    }
}

/// How a reply travels: `"> quote\n\ntyped"` (the host has no replyTo, and agents read it as markdown). The UI's
/// `ReplyQuote` builds and shows it; list previews in this module need only the split.
public enum ReplyQuoteText {
    /// Leading `> ` lines followed by a blank line and then the body. Anything else has no quote and is all body.
    public static func split(_ text: String) -> (quote: String?, body: String) {
        let lines = text.components(separatedBy: "\n")
        var n = 0
        while n < lines.count, lines[n].hasPrefix("> ") || lines[n] == ">" { n += 1 }
        guard n > 0, n + 1 < lines.count, lines[n].trimmingCharacters(in: .whitespaces).isEmpty else { return (nil, text) }
        let body = lines[(n + 1)...].joined(separator: "\n")
        guard !body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return (nil, text) }
        return (lines[..<n].map { String($0.dropFirst(2)) }.joined(separator: "\n"), body)
    }
}
