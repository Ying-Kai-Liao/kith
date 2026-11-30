import KithKit

/// Who a topic card's latest line is credited to when it is not an agent.
enum TopicLatest {
    /// "You" for the owner's own words, who started it for a user entry someone else prompted; nil for a non-user entry.
    static func name(_ entry: Entry, prompters: PromptNames) -> String? {
        guard entry.kind == "user" else { return nil }
        return entry.promptSource() == .others ? prompters.label(entry.resolvedPrompter()) : "You"
    }
}
