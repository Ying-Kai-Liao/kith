import KithKit

/// "Reply" on a message (client-side; the host has no replyTo): the composer shows the quoted line as a card, and the
/// message that goes out starts with it as a markdown blockquote. In the thread that blockquote is drawn as a
/// `ReplyQuoteBlock` above what was typed.
enum ReplyQuote {
    /// Longest quote: a pasted wall of text must not become the whole message.
    static let maxLength = 200

    /// The quoted message's first non-empty line, as plain words ("## Plan" quotes as "Plan"); nil when there is
    /// nothing to quote (a file with no text). A message that is itself a reply quotes what was typed, not its quote.
    static func line(of entry: Entry) -> String? { line(ofText: entry.data.text ?? "") }

    /// The same for a message that is only text (a person chat's).
    static func line(ofText text: String) -> String? {
        let body = split(text).body
        let first = body.split(whereSeparator: \.isNewline).map { plain(String($0)) }.first { !$0.isEmpty }
        guard let first else { return nil }
        return first.count > maxLength ? String(first.prefix(maxLength)) + "…" : first
    }

    /// One line without its markdown markers: `#`, `>`, `- `, `* `, `1. `, `**` and backticks.
    static func plain(_ line: String) -> String {
        var s = Substring(line.trimmingCharacters(in: .whitespaces))
        while true {
            if s.hasPrefix("#") {
                s = s.drop { $0 == "#" }
            } else if s.hasPrefix(">") {
                s = s.dropFirst()
            } else if s.hasPrefix("- ") || s.hasPrefix("* ") {
                s = s.dropFirst(2)
            } else if let dot = s.firstIndex(of: "."), dot != s.startIndex, s[..<dot].allSatisfy(\.isNumber),
                      s[s.index(after: dot)...].hasPrefix(" ") {
                s = s[s.index(after: dot)...]
            } else {
                break
            }
            s = s.drop { $0 == " " }
        }
        return String(s).replacingOccurrences(of: "**", with: "").replacingOccurrences(of: "`", with: "")
            .trimmingCharacters(in: .whitespaces)
    }

    /// What is sent: the quote as a "> " blockquote, a blank line, then what was typed.
    static func compose(quote: String?, text: String) -> String {
        guard let quote, !quote.isEmpty else { return text }
        return "> \(quote)\n\n\(text)"
    }

    /// A sent reply taken apart: the quote (nil when the text has none) and what was typed. Replies sent before the
    /// redesign split the same way.
    static func split(_ text: String) -> (quote: String?, body: String) { ReplyQuoteText.split(text) }

    /// The message a quote came from: the newest loaded entry before `id` (else before the end) that quotes as the same
    /// line. A trailing "…" is ignored: it only says the line was cut.
    static func original(of quote: String, before id: String?, in entries: [Entry]) -> Entry? {
        let want = uncut(quote)
        let end = id.flatMap { id in entries.firstIndex { $0.id == id } } ?? entries.endIndex
        return entries[..<end].last { entry in line(of: entry).map(uncut) == want }
    }

    private static func uncut(_ line: String) -> String { line.hasSuffix("…") ? String(line.dropLast()) : line }
}

/// Where a shown quote points: the line, the message it came from when that is loaded, and who wrote it (only
/// shown in groups and rooms).
struct ReplyOrigin: Equatable {
    var quote: String
    var entry: String?
    var author: String?
}

extension BotStore {
    /// Who wrote a message, for a quote: "You" for one's own.
    func replyName(of entry: Entry) -> String {
        if entry.kind == "user" {
            if let name = speakerName(of: entry) { return name }
            guard entry.promptSource(thread: nil) == .others else { return "You" }
            return promptNames.label(entry.resolvedPrompter(thread: nil))
        }
        return authorName(entry.data.author ?? entry.botId)
    }

    /// The quote a sent message shows: its line, where it came from and, in a group or room, who said it.
    func replyOrigin(of entry: Entry, quote: String, inGroup: Bool) -> ReplyOrigin {
        let original = ReplyQuote.original(of: quote, before: entry.id, in: allEntries(entry.botId))
        return ReplyOrigin(quote: quote, entry: original?.id, author: inGroup ? original.map(replyName(of:)) : nil)
    }
}
