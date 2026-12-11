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
}
