import Foundation

/// One row of an invited person's Work: a topic of one source, as the designer's spec words it.
public struct MemberWorkLine: Hashable, Sendable {
    public var lead: String
    public var middle: String
    public var tail: String
    public var text: String { lead + middle + tail }
}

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
    /// The same line in parts.
    public var parts: MemberWorkLine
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
    /// The designer's footer; it names the owner when there is one, and never guesses a pronoun.
    public static func footer(owners: [String]) -> String {
        guard owners.count == 1, let owner = owners.first else { return "Only topics you\u{2019}re part of. Everything else stays with its owner." }
        return "Only topics you\u{2019}re part of. Everything else stays \(owner)\u{2019}s."
    }

    public static func sourceName(_ open: HostContract.MemberWorkOpen, owner: String, roomNames: [String: String]) -> String {
        open.kind == "chat" ? "Your chat with \(owner)" : (roomNames[open.id] ?? "A group")
    }

    /// The line under the title in three parts, so a view can cut the middle and never the end: "<source> · " leads,
    /// then the topic's last shown line (empty when the owner has the call), then ": your call" or "Waiting on <owner>".
    public static func lineParts(_ topic: HostContract.MemberWorkTopic, source: String, owner: String) -> MemberWorkLine {
        var text = topic.line.trimmingCharacters(in: .whitespacesAndNewlines)
        while let last = text.last, ".:!".contains(last) { text.removeLast() }
        switch topic.waitingOn {
        case "you": return MemberWorkLine(lead: "\(source) \u{00B7} ", middle: text, tail: text.isEmpty ? "Your call" : ": your call")
        case "owner": return MemberWorkLine(lead: "\(source) \u{00B7} ", middle: "", tail: "Waiting on \(topic.ownerName ?? owner)")
        default: return MemberWorkLine(lead: text.isEmpty ? source : "\(source) \u{00B7} ", middle: text, tail: "")
        }
    }

    /// "<source> · <state or last shown line>": her call is "<line>: your call", the owner's is "Waiting on <owner>".
    public static func line(_ topic: HostContract.MemberWorkTopic, source: String, owner: String) -> String {
        lineParts(topic, source: source, owner: owner).text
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
                                     line: line(topic, source: source, owner: input.owner),
                                     parts: lineParts(topic, source: source, owner: input.owner))
            }
            return MemberWorkSection(id: input.computerId, owner: input.owner, rows: rows, unreachable: input.unreachable && rows.isEmpty)
        }
    }
}
