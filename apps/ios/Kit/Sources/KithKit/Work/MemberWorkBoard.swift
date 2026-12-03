import Foundation

/// One row of an invited person's Work: a topic of one source, as the designer's spec words it.
public struct MemberWorkRow: Identifiable, Hashable, Sendable {
    public var id: String
    public var computerId: ComputerID
    public var topic: HostContract.MemberWorkTopic
    /// "Your chat with Kai", or the room's name.
    public var source: String
    /// The agent whose face shows: the last the host names (it lists them in the order they spoke).
    public var agent: String?
    /// The host says it is her call: a red dot leads the line.
    public var yourCall: Bool
    /// The line under the title, without the dot.
    public var line: String
}

/// One owner's computer she joined: its rows, or the word that it could not be reached.
public struct MemberWorkSection: Identifiable, Hashable, Sendable {
    public var id: ComputerID
    public var owner: String
    public var rows: [MemberWorkRow]
    public var unreachable: Bool

    public var count: String { rows.count == 1 ? "1 topic" : "\(rows.count) topics" }
}

/// What one joined computer gives the board: its topics, whose it is, and how its rooms are named.
public struct MemberWorkInput: Sendable {
    public var computerId: ComputerID
    public var owner: String
    public var topics: [HostContract.MemberWorkTopic]
    public var roomNames: [String: String]
    public var unreachable: Bool

    public init(computerId: ComputerID, owner: String, topics: [HostContract.MemberWorkTopic], roomNames: [String: String], unreachable: Bool) {
        self.computerId = computerId
        self.owner = owner
        self.topics = topics
        self.roomNames = roomNames
        self.unreachable = unreachable
    }
}

/// The pure part of the invited person's Work: wording, order, sections.
public enum MemberWorkBoard {
    /// The designer's footer; it names the owner, and says "his" only for Kai.
    public static func footer(owners: [String]) -> String {
        guard owners.count == 1, let owner = owners.first else { return "Only topics you\u{2019}re part of. Other work stays with its owner." }
        return "Only topics you\u{2019}re part of. \(owner)\u{2019}s other work stays \(owner == "Kai" ? "his" : "theirs")."
    }

    public static func sourceName(_ open: HostContract.MemberWorkOpen, owner: String, roomNames: [String: String]) -> String {
        open.kind == "chat" ? "Your chat with \(owner)" : (roomNames[open.id] ?? "A group")
    }

    /// "<source> · <last shown line>"; her call adds ": your call" to the line, the owner's ends with "Waiting on <owner>".
    public static func line(_ topic: HostContract.MemberWorkTopic, source: String, owner: String) -> String {
        var text = topic.line.trimmingCharacters(in: .whitespacesAndNewlines)
        while let last = text.last, ".:!".contains(last) { text.removeLast() }
        switch topic.waitingOn {
        case "you": return "\(source) \u{00B7} \(text.isEmpty ? "Your call" : "\(text): your call")"
        case "owner": return [source, text, "Waiting on \(topic.ownerName ?? owner)"].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
        default: return [source, text].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
        }
    }

    /// Her call first, then the newest.
    public static func order(_ topics: [HostContract.MemberWorkTopic]) -> [HostContract.MemberWorkTopic] {
        topics.enumerated().sorted { a, b in
            let (x, y) = (a.element, b.element)
            if (x.waitingOn == "you") != (y.waitingOn == "you") { return x.waitingOn == "you" }
            if x.updatedAt != y.updatedAt { return x.updatedAt > y.updatedAt }
            return a.offset < b.offset
        }.map(\.element)
    }

    /// One section per joined computer, in the order given, even with one; topics of different sources never merge.
    public static func sections(_ inputs: [MemberWorkInput]) -> [MemberWorkSection] {
        inputs.map { input in
            let rows = order(input.topics).map { topic -> MemberWorkRow in
                let source = sourceName(topic.open, owner: input.owner, roomNames: input.roomNames)
                return MemberWorkRow(id: "\(input.computerId)/\(topic.open.kind)/\(topic.id)", computerId: input.computerId, topic: topic,
                                     source: source, agent: topic.agents.last, yourCall: topic.waitingOn == "you",
                                     line: line(topic, source: source, owner: input.owner))
            }
            return MemberWorkSection(id: input.computerId, owner: input.owner, rows: rows, unreachable: input.unreachable && rows.isEmpty)
        }
    }
}
