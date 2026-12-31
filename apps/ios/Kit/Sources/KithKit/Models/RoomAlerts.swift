import Foundation

/// What a group says outside its chat: the list row's mark and words, and who is in it (designer group-people 5 and 11).

/// "3 people, 1 agent", "3 people", "2 agents", "Only you". Zero is left out; one person is you, so it is not counted.
/// `bots` are outside bots someone brought in, never the group's own agents.
public enum WhoIsIn {
    public static func line(people: Int, agents: Int, bots: Int = 0) -> String {
        var parts: [String] = []
        if people > 1 { parts.append("\(people) people") }
        if agents > 0 { parts.append(agents == 1 ? "1 agent" : "\(agents) agents") }
        if bots > 0 { parts.append(bots == 1 ? "1 bot" : "\(bots) bots") }
        return parts.isEmpty ? "Only you" : parts.joined(separator: ", ")
    }
}

/// The mark on a row: one number for people's messages plus questions for you, else the dot for what only an agent said.
public struct RowAttention: Equatable, Sendable {
    public var count: Int
    /// People's unread messages, which is what "new messages" means.
    public var messages: Int
    /// The dot (and a bold name) when there is no number.
    public var unread: Bool
    public var muted: Bool

    /// `unreadPeople` is nil from a host before it (and on a chat that is no group): the dot and the number of questions,
    /// as before.
    public init(waiting: Int, unread: Int, unreadPeople: Int?, muted: Bool) {
        messages = max(unreadPeople ?? 0, 0)
        count = waiting + messages
        self.unread = unreadPeople == nil ? unread > 0 : messages == 0 && unread > 0
        self.muted = muted
    }
}

public enum RowPreview {
    /// The computer names a group's last speaker in full ("Ines Duarte: ..."); the row uses the first name.
    public static func firstNamed(_ line: String, people: [String]) -> String {
        for name in people where line.hasPrefix(name + ": ") {
            return PersonName.first(name) + line.dropFirst(name.count)
        }
        return line
    }

    /// An invited person's room has no line from the computer: the newest thing said, with who said it. Join and leave
    /// lines and cards are not messages. A computer that sends no `unreadPeople` gets the line it always had.
    public static func member(_ entries: [Entry], room: HostContract.MyRoom) -> (line: String?, at: Int64)? {
        if room.unreadPeople == nil {
            let last = entries.last { $0.seq != Int64.max }
            return last.map { (RoomUnsend.preview(last: $0) ?? $0.data.text, $0.createdAt) }
        }
        guard let last = entries.last(where: { $0.seq != Int64.max && ($0.kind == "user" || ($0.kind == "agent" && $0.data.final == true)) })
        else { return nil }
        let words = MessagePreview.text(last.data.text ?? "")
        let said = words.isEmpty ? last.data.attachments?.first?.name ?? "" : words
        let body = RoomUnsend.isUnsent(last) ? RoomUnsend.unsentLine : said
        let speaker: String?
        if last.kind == "agent" {
            speaker = room.agentList?.first { $0.id == last.data.author }?.name
        } else if last.isRoomBotPost {
            speaker = last.data.roomBot?.name
        } else if let person = last.postingPerson(invitee: true, owner: MemberRoomLogic.ownerName(room), known: { key in
            room.members?.first { $0.key == key }?.name
        }) {
            let first = PersonName.first(person.name)
            speaker = first == MemberRoomLogic.ownerLabel ? MemberRoomLogic.capitalized(first) : first
        } else {
            speaker = "You"
        }
        return (speaker.map { "\($0): \(body)" } ?? body, last.createdAt)
    }
}

/// A push about a person's message in a group. The title is the whole line ("Ines Duarte in Spring menu") and there is
/// never a subtitle.
public enum MessagePush {
    public static let category = "message"
    /// Shown when the sealed words can't be opened on this phone.
    public static let unreadable = "New message. Open Kith to read it."
}

/// Where a tapped push leads: the chat, and for a person's message the message. Nil: it names no chat.
public struct PushTap: Equatable, Sendable {
    public var context: String
    public var computerId: String
    public var botId: String
    /// A person's message in a group, whose chat closes quietly if it is no longer the reader's.
    public var isMessage: Bool
    public var entryId: String?

    public init?(category: String, info: [AnyHashable: Any]) {
        guard let context = info["ctx"] as? String, let computerId = info["computerId"] as? String,
              let botId = info["botId"] as? String else { return nil }
        self.context = context
        self.computerId = computerId
        self.botId = botId
        isMessage = category == MessagePush.category
        entryId = isMessage ? info["entryId"] as? String : nil
    }
}
