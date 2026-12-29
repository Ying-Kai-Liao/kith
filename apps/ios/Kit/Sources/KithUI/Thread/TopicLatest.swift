import KithKit

/// Who a topic card's latest line is credited to when it is not an agent.
enum TopicLatest {
    /// "You" for the owner's own words, who started it for a user entry someone else prompted; nil for a non-user entry.
    /// `speaker`: the outside bot or other person who posted it (`BotStore.speakerName`).
    static func name(_ entry: Entry, prompters: PromptNames, speaker: String? = nil) -> String? {
        guard entry.kind == "user" else { return nil }
        if let speaker { return speaker }
        return entry.promptSource() == .others ? prompters.label(entry.resolvedPrompter()) : "You"
    }
}
