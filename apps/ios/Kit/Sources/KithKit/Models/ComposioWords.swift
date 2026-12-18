import Foundation

/// The sentences the Composio screens say, kept apart from the views so they can be tested. Words are "agents";
/// connection ids, toolkit slugs and `composio-<app>` ids never reach the screen.
public enum ComposioWords {
    /// Composio's description cut at its first sentence; empty when there is none (never the slug).
    public static func firstSentence(_ description: String?) -> String {
        let text = (description ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard let end = text.indices.first(where: { i in
            ".!?".contains(text[i]) && (text.index(after: i) == text.endIndex || text[text.index(after: i)] == " ")
        }) else { return text }
        return String(text[...end])
    }

    /// "a", "a and b", "a, b and c".
    public static func join(_ names: [String]) -> String {
        guard names.count > 1 else { return names.joined() }
        return names.dropLast().joined(separator: ", ") + " and " + names[names.count - 1]
    }

    /// The Disconnect dialog's message: who loses the app.
    public static func disconnectMessage(app: String, agents: [String]) -> String {
        let holders = agents.isEmpty ? "No agent uses it now." : "\(join(agents)) \(agents.count == 1 ? "loses" : "lose") it."
        return "Composio forgets your \(app) sign-in. \(holders)"
    }

    /// The remove-key dialog's message: who loses what.
    public static func removeKeyMessage(agents: [String], apps: [String]) -> String {
        if apps.isEmpty { return "No apps are connected through it." }
        let who = agents.isEmpty ? "Agents lose" : "\(join(agents)) \(agents.count == 1 ? "loses" : "lose")"
        return "\(who) \(join(apps)) until you add a key again."
    }

    /// The host's remove error is a whole sentence; this one means some of the app was removed, so removing it again finishes it.
    public static func disconnectedButLeft(_ message: String) -> Bool { message.hasPrefix("Couldn't finish removing") }

    /// Composio statuses that will not turn active by waiting.
    public static func finishedBadly(_ status: String) -> Bool { ["failed", "expired", "inactive"].contains(status) }
}
