import Foundation

/// When a person's message starts a new run in a group (their face, name and time show again). The author changing and a
/// join or leave line in between already break a run where the rows are built; this is the time rule.
public enum ChatRuns {
    public static let gap: TimeInterval = 5 * 60

    /// `author` is the row's grouping key; `people` says the chat is a group with people in it, where one's own messages
    /// and the agents' run by the same rule. An agent's rows elsewhere are left as they were.
    public static func lapsed(author: String, previous: Date?, at: Date, people: Bool) -> Bool {
        guard author.hasPrefix("person:") || (people && (author == "user" || author.hasPrefix("agent:"))), let previous else { return false }
        return at.timeIntervalSince(previous) > gap
    }
}
