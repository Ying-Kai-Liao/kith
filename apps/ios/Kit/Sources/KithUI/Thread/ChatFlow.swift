import Foundation
import KithKit

// What the 1:1 chat's main flow is made of (Kith Imported v52): Kai's messages and the agent's replies to Kai; everything
// else folds. Pure, so each rule is tested without a view.

/// A wake-up the host sent into a session. v52 drops them: no row, no count. The host marks none, so this matches the
/// words: the wake prompt a terminal-imported session shows ("[kith wake <run>] ..."), and the info notice the host posts
/// for a wake (host `cards/resume.rs`, its "[kith wake <run>] " prefix already stripped). The match is narrow: any other
/// info notice ("Stopped.", "The agent hit its output limit.") still shows.
enum WakeUp {
    static func isWake(_ entry: Entry) -> Bool {
        let text = entry.data.text ?? ""
        switch entry.kind {
        case "user": return text.hasPrefix("[kith wake ")
        case "notice": return entry.data.style != "error" && isWakeNotice(text)
        default: return false
        }
    }

    static func isWakeNotice(_ text: String) -> Bool {
        if text.hasPrefix("[kith wake ") || text.hasSuffix("; go on.") || text.hasSuffix("Use it through kith-auth exec; never print it.") {
            return true
        }
        // "<N> things happened while this session was idle:"
        let words = text.split(separator: " ", maxSplits: 1)
        return words.count == 2 && Int(words[0]) != nil && words[1].hasPrefix("things happened while this session was idle:")
    }
}

/// Kai's own long message: more than four lines folds to a gist with a "more · N lines" button.
enum OwnGist {
    static let maxLines = 4
    /// Characters of one line of the bubble, for counting a long unbroken paragraph as the lines it wraps to.
    static let columns = 34
    static let minSentence = 12
    static let cut = 140

    /// Lines the text takes: its own line breaks, a long line counting as the lines it wraps to.
    static func lines(_ text: String) -> Int {
        text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
            .reduce(0) { $0 + max(1, ($1.count + columns - 1) / columns) }
    }

    /// The first sentence of at least 12 characters, else the first 140 characters and "…".
    static func gist(of text: String) -> String {
        let chars = Array(text.split(whereSeparator: \.isWhitespace).joined(separator: " "))
        var i = minSentence
        while i < chars.count {
            if "。！？.!?".contains(chars[i]), i + 1 == chars.count || chars[i + 1] == " " {
                return String(chars[...i])
            }
            i += 1
        }
        return chars.count > cut ? String(chars.prefix(cut)) + "…" : String(chars)
    }

    /// The gist and the line count when the message folds; nil when it stays whole.
    static func folded(_ text: String) -> (gist: String, lines: Int)? {
        let n = lines(text)
        return n > maxLines ? (gist(of: text), n) : nil
    }

    static func moreTitle(lines: Int) -> String { "more · \(lines) lines" }

    /// A message typed in a terminal at the Mac carries a small tag.
    static let terminalTag = "in Claude Code, at your Mac"
    static func isTerminal(_ entry: Entry) -> Bool { entry.data.prompter?.kind == "terminal" }
}

/// An answered ask as one line: "<answer> · <question>" ("Decision: " in front of a decision's question); "No answer"
/// when nobody did.
struct AskPill: Equatable {
    var answer: String
    var question: String
    var ok: Bool

    static let noAnswer = "No answer"

    /// Nobody answered: shown muted.
    var muted: Bool { answer == Self.noAnswer }
    var text: String { question.isEmpty ? answer : "\(answer) · \(question)" }

    /// Nil while the ask is pending (it keeps its full card), and for entries that are not asks.
    static func of(_ entry: Entry) -> AskPill? {
        guard entry.kind == "permission", let fold = CardFold.of(entry) else { return nil }
        let d = entry.data
        if d.isSecretCard, let s = d.secret {
            let access = d.card == "account"
            let thing = "\(s.service) \(access ? "access" : "key")"
            switch s.state {
            case "saved": return AskPill(answer: access ? "Allowed" : "Saved", question: thing, ok: true)
            case "denied": return AskPill(answer: "Not now", question: thing, ok: false)
            default: return AskPill(answer: noAnswer, question: thing, ok: false)
            }
        }
        if d.limit != nil { return AskPill(answer: fold.text, question: "", ok: fold.ok) }
        var question = (d.card == "decision" ? "Decision: " : "") + (d.title ?? "")
        guard d.status == "answered" else { return AskPill(answer: noAnswer, question: question, ok: false) }
        let option = d.options?.first { $0.optionId == d.selected }?.name
        var said = d.outcome.flatMap { $0.isEmpty ? nil : $0 } ?? option ?? "Answered"
        // "Allowed, and remembered for personal: mcp__x__tool" reads "Always allowed · tool", as the prototype's
        // approvals do ("Always allowed", the tool without its server prefix), so the tool name has room to show.
        if d.card != "decision", let colon = said.range(of: ": ") {
            let full = String(said[colon.upperBound...])
            var tool = full
            if said.contains("remembered") { said = "Always allowed" } else { said = String(said[..<colon.lowerBound]) }
            if tool.hasPrefix("mcp__"), let last = tool.range(of: "__", options: .backwards), last.upperBound < tool.endIndex {
                tool = String(tool[last.upperBound...])
            }
            if question == full { question = tool }
            if !tool.isEmpty, !question.contains(tool) { question = question.isEmpty ? tool : "\(tool) · \(question)" }
        }
        return AskPill(answer: said, question: question, ok: fold.ok)
    }
}

/// What the "Worked with" line says. Names are resolved by the caller, so this stays free of the store.
struct RunLine: Equatable {
    /// Who prompted, in order, each once.
    var who: [String] = []
    /// The agent's replies (an exchange with another bot counts as one each).
    var replies = 0
    var topics: [String] = []
    /// The agent is still working on it.
    var live = false
    /// The face on the line: the last bot that replied.
    var botId: String?

    /// "Worked with Dex, a flow manager +1".
    var headline: String {
        let verb = live ? "Working with" : "Worked with"
        return who.isEmpty ? "\(verb) others" : "\(verb) \(Self.list(who))"
    }

    /// " · 3 replies · Trip planning, Budget +1"; empty when there is nothing to add.
    var detail: String {
        var parts: [String] = []
        if replies > 0 { parts.append(replies == 1 ? "1 reply" : "\(replies) replies") }
        if !topics.isEmpty { parts.append(Self.list(topics)) }
        return parts.isEmpty ? "" : " · " + parts.joined(separator: " · ")
    }

    var accessibilityLabel: String { headline + detail + (live ? ", still going" : "") }

    /// At most two, then "+N".
    static func list(_ names: [String]) -> String {
        names.prefix(2).joined(separator: ", ") + (names.count > 2 ? " +\(names.count - 2)" : "")
    }
}

/// How a prompter is named on the line and on its one-line row.
struct PromptNames {
    /// The person, bot or session behind a prompter's `name` (an id); nil when it is not known.
    var resolve: (EntryPrompter) -> String? = { $0.name }
    /// The name of the bot on the other side of an exchange (by its id).
    var peer: (String) -> String = { $0 }

    func label(_ prompter: EntryPrompter?) -> String {
        guard let prompter else { return "someone" }
        let known = resolve(prompter).flatMap { $0.isEmpty ? nil : $0 }
        switch prompter.kind {
        case "manager": return "a flow manager"
        case "schedule": return known ?? "a schedule"
        case "agent": return known ?? "an agent"
        default: return known ?? "someone"
        }
    }
}

/// The topic divider of v52 (`f-subj`): the topic's title between hairlines, where the flow goes into a topic.
enum TopicDivider {
    /// `items` with a divider before each topic card; dated unless a time separator sits right above.
    static func insert(into items: [ChatItem]) -> [ChatItem] {
        var out: [ChatItem] = []
        for item in items {
            if case let .topic(group) = item.kind {
                var dated = true
                if case .separator? = out.last?.kind { dated = false }
                out.append(ChatItem(id: "subj-\(group.id)", kind: .subject(group, dated: dated)))
            }
            out.append(item)
        }
        return out
    }
}

/// Which folds are open at the chat's level: Full opens them all, Gist folds them; a fold the reader opened or closed on
/// its own keeps that until the level changes, and a search result inside always opens it.
enum FoldLevel {
    static func isOpen(gistMode: Bool, own: Bool?, focused: Bool = false) -> Bool {
        (own ?? !gistMode) || focused
    }
}
