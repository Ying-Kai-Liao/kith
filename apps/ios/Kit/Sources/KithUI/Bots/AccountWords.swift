import Foundation
import KithKit

/// How the accounts and backups pages say an account: by its name, with the engine apart, and its state as a sentence.
enum AccountWords {
    /// `claude:work` is "work"; an account with no name is its engine.
    static func name(_ id: String) -> String {
        if let colon = id.firstIndex(of: ":") { return String(id[id.index(after: colon)...]) }
        return engine(id)
    }

    static func engine(_ harness: String) -> String {
        let base = harness.split(separator: ":").first.map(String.init) ?? harness
        switch base {
        case "claude", "claude-api": return "Claude Code"
        case "codex": return "Codex"
        default: return HqSetting.display(base)
        }
    }

    /// "ready" as "Ready"; "out until 6:16 PM (rate limit)" as "Out until 6:16 PM", the reason left to the computer.
    static func sentence(_ state: String) -> String {
        var text = state
        if let open = text.range(of: " (") { text = String(text[..<open.lowerBound]) }
        return text.prefix(1).uppercased() + text.dropFirst()
    }

    /// A backup's state in the accounts page's words: "Out until 10:08 PM", else "Ready" or why it can't run.
    static func state(_ entry: BackupEntry, now: Date = Date()) -> String {
        if let until = entry.outUntil, until > now {
            let sameDay = Calendar.current.isDate(until, inSameDayAs: now)
            let time = sameDay ? until.formatted(date: .omitted, time: .shortened) : until.formatted(.dateTime.month(.abbreviated).day().hour().minute())
            return "Out until \(time)"
        }
        return sentence(entry.state(now: now))
    }
}
