import Foundation

/// The room's message box: which agent a message is for, and the sends it makes. Pure, so the rules are tested without a
/// view. (designer 12-01: one `@agent` tag, by default whoever spoke last; two tags make two sends; never a disabled box.)
public enum RoomSend {
    /// One send: `text` to `botId`, from a thread the room shows (the host takes the topic from it).
    public struct Plan: Equatable, Sendable {
        public var botId: String
        public var text: String
        public var from: HostContract.SendFrom

        public init(botId: String, text: String, from: HostContract.SendFrom) {
            self.botId = botId
            self.text = text
            self.from = from
        }
    }

    /// The agent the box is tagged with when the room opens: who spoke last in it, else the topic's own last agent (a
    /// room of one-shot asks has only the agent that was asked).
    public static func defaultTag(entries: [Entry], topicAgents: [String]) -> String? {
        let said = entries.filter { $0.kind == "agent" && $0.data.final != false }
            .sorted { ($0.createdAt, $0.seq) < ($1.createdAt, $1.seq) }
        if let last = said.last { return last.data.author ?? last.botId }
        return topicAgents.last ?? entries.last?.botId
    }

    /// A thread the room shows, for `send.from`: the newest entry in a thread (or a task's root), else the newest entry.
    public static func root(in entries: [Entry]) -> HostContract.SendFrom? {
        let sorted = entries.sorted { ($0.createdAt, $0.seq) < ($1.createdAt, $1.seq) }
        func real(_ e: Entry) -> Bool { !e.id.hasPrefix("local-") }
        if let e = sorted.last(where: { real($0) && ($0.threadId != nil || $0.isTask) }) {
            return HostContract.SendFrom(botId: e.botId, rootId: e.threadId ?? e.id)
        }
        return sorted.last(where: real).map { HostContract.SendFrom(botId: $0.botId, rootId: $0.threadId ?? $0.id) }
    }

    /// The agents `@` lists: the room's own first (in the order they spoke), then the rest, none twice.
    public static func choices(inRoom room: [String], all: [String]) -> [(id: String, inTopic: Bool)] {
        var seen = Set<String>()
        var out: [(id: String, inTopic: Bool)] = []
        for id in room where seen.insert(id).inserted { out.append((id, true)) }
        for id in all where seen.insert(id).inserted { out.append((id, false)) }
        return out
    }

    /// Picking from `@`: the first pick swaps the default tag; a pick after that adds another (two tags, two sends); a
    /// tagged agent picked again is untagged, unless it is the only one.
    public static func pick(_ agent: String, tags: [String], swapped: Bool) -> (tags: [String], swapped: Bool) {
        if !swapped { return ([agent], true) }
        if let at = tags.firstIndex(of: agent) {
            guard tags.count > 1 else { return (tags, true) }
            var next = tags
            next.remove(at: at)
            return (next, true)
        }
        return (tags + [agent], true)
    }

    /// One send per tag. Nothing when there is no text, no tag or no thread to send from.
    public static func plans(text: String, tags: [String], from: HostContract.SendFrom?) -> [Plan] {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let from else { return [] }
        var seen = Set<String>()
        return tags.filter { seen.insert($0).inserted }.map { Plan(botId: $0, text: trimmed, from: from) }
    }
}
