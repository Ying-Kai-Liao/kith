import Foundation

/// One agent's topics for its page's glance card: the host's `workItems` filtered to the agent, so the numbers are
/// Work's own. Owner only, like Work. Small chats are not listed by the host, so they are not counted here either.
public struct AgentTopics: Sendable, Hashable {
    /// How many topics the agent has in Work's window.
    public var count: Int
    /// How many of them wait on the owner.
    public var waiting: Int
    /// The newest few, newest first.
    public var newest: [WorkTopic]

    public static let newestLimit = 5

    public init(count: Int = 0, waiting: Int = 0, newest: [WorkTopic] = []) {
        self.count = count
        self.waiting = waiting
        self.newest = newest
    }

    /// `ownsChat` says whether a chat is this agent's: two agents can share a topic, and the ask may be the other's.
    public init(_ answer: WorkAnswer, ownsChat: (String) -> Bool = { _ in true }) {
        // The host groups by project, so the newest come from sorting the flat list.
        let topics = answer.topics.sorted { $0.updatedAt > $1.updatedAt }
        self.init(count: topics.count, waiting: topics.filter { $0.ask.map { ownsChat($0.chat) } ?? false }.count, newest: Array(topics.prefix(Self.newestLimit)))
    }

    /// The card's status line.
    public var status: String {
        if waiting > 0 { return "\(waiting) waiting on you" }
        if count == 0 { return "No topics yet" }
        return count == 1 ? "1 topic" : "\(count) topics"
    }
}

extension WorkHost {
    /// The agent's topics, or the error (an older host answers "unknown method": `KithScheduleListing.isUnknownMethod`).
    public func agentTopics(_ agent: String, ownsChat: (String) -> Bool = { _ in true }) async throws -> AgentTopics {
        AgentTopics(try await workItems(project: nil, agent: agent), ownsChat: ownsChat)
    }
}
