import KithKit
import SwiftUI

/// One line on an agent's Permissions page.
struct PermissionLine: Identifiable, Equatable {
    let id: String
    let text: String
    let detail: String?
    /// Where the rule comes from ("Comes with it", "You allowed it"); nil until the host sends `agentRules` with source tags.
    var source: String?
    /// The owner can take it away from here: today only what "Always allow" remembered.
    let removable: Bool
}

/// A titled group of lines: "Allow without asking", later "Always ask" and "Never".
struct PermissionGroup: Identifiable, Equatable {
    let id: String
    let title: String
    let footer: String?
    let emptyNote: String
    let lines: [PermissionLine]
}

/// What the Permissions page lists. Today that is the owner's "Always allow" rules (`allowedRules`). The page draws
/// whatever groups this returns, so the later PR that wires the host's `agentRules` (package allow / ask / deny with
/// source tags) adds its groups here and leaves the view alone.
enum AgentPermissions {
    static func groups(allowed: AllowedList, ago: (Date, Date) -> String, now: Date = .now) -> [PermissionGroup] {
        [PermissionGroup(
            id: "allowed", title: "Allowed without asking",
            footer: allowed.allowed.isEmpty ? nil : "A removed rule is gone at this agent's next run.",
            emptyNote: "Nothing yet. “Always allow” on a blocked action lands here.",
            lines: allowed.allowed.map {
                PermissionLine(id: "allowed/" + $0.id, text: $0.text(), detail: $0.detail(now: now, ago: ago), source: nil, removable: true)
            })]
    }

    /// The merged rules from `agentRules`, grouped Allow, Ask, Never in the host's order. Only a rule from
    /// allowed.json (it carries an id) can be removed; the package's own rules are read-only.
    static func groups(rules: [HostContract.AgentRule]) -> [PermissionGroup] {
        let lists: [(key: String, title: String, empty: String)] = [
            ("allow", "Allowed without asking", "Nothing yet. “Always allow” on a blocked action lands here."),
            ("ask", "Always ask", "Nothing here."),
            ("deny", "Never", "Nothing here."),
        ]
        return lists.map { list in
            let own = rules.filter { $0.list == list.key }
            let lines = own.enumerated().map { index, rule -> PermissionLine in
                let owned = rule.source == "allowed.json" && rule.id != nil
                return PermissionLine(id: owned ? "allowed/" + rule.id! : "\(list.key)/\(index)", text: rule.rule, detail: nil,
                                      source: owned ? "You allowed it" : "Comes with it", removable: owned)
            }
            return PermissionGroup(id: list.key, title: list.title,
                                   footer: list.key == "allow" && lines.contains { $0.removable } ? "A removed rule is gone at this agent's next run." : nil,
                                   emptyNote: list.empty, lines: lines)
        }
    }

    /// The rule id a removable line stands for.
    static func ruleId(_ line: PermissionLine) -> String { String(line.id.dropFirst("allowed/".count)) }

    /// The mode names on the Asks before page and in Advanced's row, in the board's words.
    static func modeName(_ mode: String) -> String {
        switch HqSetting.permissionMode(mode) {
        case "auto": "Risky steps"
        case "bypassPermissions": "Never asks"
        default: HqSetting.permissionLabel(mode)
        }
    }

    /// One short line under each mode; the longer ones in KithKit don't fit a row.
    static func modeLine(_ mode: String) -> String? {
        switch HqSetting.permissionMode(mode) {
        case "default": "Asks the first time"
        case "acceptEdits": "Edits without asking"
        case "plan": "Plans, changes nothing"
        case "auto": "Asks only for risky steps"
        case "bypassPermissions": "No checks"
        default: nil
        }
    }

    /// The mode that is ticked, as the Advanced row shows it.
    static func askLabel(_ info: KithInfo?) -> String? {
        info.map { modeName($0.permissionMode ?? "auto") }
    }
}
