import KithKit
import Foundation

/// One line of a person chat: a message, or a system line (removed, added back, a new device, one that couldn't be read).
public struct PersonChatItem: Codable, Identifiable, Equatable, Sendable {
    public enum Kind: String, Codable, Sendable {
        case mine, theirs, unreadable
        case removedByMe, removedByThem, addedBackByMe, addedBackByThem
        /// `text` is the platform ("iPhone"); `computer` says it is a computer.
        case newDevice
        /// The owner brought an agent into the chat (`join` says which and at what level). Only on the sealing sender's own
        /// say-so: see `PersonChatTrust`.
        case agentJoined
        /// The other account added this one by code. `text` is how: "scan" or "link". Only on the adder's own say-so
        /// (`ofUser` is the sealing sender), and only on the receiving side: the adder's other phones show nothing.
        case contactAdded
        /// This account added the person by code (a local line, "You added <name>"; `text` is "scan" or "link").
        case addedByMe
        /// An agent shared in this chat: the card (`share`), kept on one line per card id. Only on the owner's Mac's say-so
        /// (see `ShareCardTrust`).
        case shareCard
    }

    /// The agent that wrote a message: set only when the sealed body says so and its `ofUser` is the sealing sender.
    public struct Agent: Codable, Equatable, Sendable {
        public var agent: String
        public var name: String
        public init(agent: String, name: String) { (self.agent, self.name) = (agent, name) }
    }

    /// An `agentJoined` line: who came in, and the level it came in at (`ask` or `work`).
    public struct Join: Codable, Equatable, Sendable {
        public var agent: String
        public var name: String
        public var level: String
        /// Whether this account's own agent came in; nil on lines kept before connections were mutual.
        public var byMe: Bool?
        public init(agent: String, name: String, level: String, byMe: Bool? = nil) { (self.agent, self.name, self.level, self.byMe) = (agent, name, level, byMe) }
    }

    /// Where a message of mine is. Only `mine` messages have one.
    public enum Delivery: String, Codable, Sendable {
        case sending, waiting, sent
        /// Network errors or a 5xx after the tries; Try Again is offered.
        case failed
        /// The contact ended before the cloud took it; only Delete is offered.
        case failedRemoved
    }

    public var id: String
    public var contactId: String
    public var kind: Kind
    public var text: String
    /// Milliseconds since 1970: the cloud's queue time for what arrives, the phone's clock for what it makes.
    public var at: Int64
    public var epoch: Int64
    public var delivery: Delivery?
    public var computer: Bool
    /// An agent of the owner's wrote this message; nil for one its sender wrote.
    public var author: Agent?
    public var join: Join?
    /// A `shareCard` line's card.
    public var share: ShareCard?

    public init(id: String, contactId: String, kind: Kind, text: String = "", at: Int64, epoch: Int64 = 0, delivery: Delivery? = nil,
                computer: Bool = false, author: Agent? = nil, join: Join? = nil, share: ShareCard? = nil) {
        self.id = id
        self.contactId = contactId
        self.kind = kind
        self.text = text
        self.at = at
        self.epoch = epoch
        self.delivery = delivery
        self.computer = computer
        self.author = author
        self.join = join
        self.share = share
    }

    public var isMessage: Bool { kind == .mine || kind == .theirs }
    public var isSystem: Bool { !isMessage && kind != .unreadable }
}

/// Which of a sealed body's `author` and `system` claims are believed. Only the sealing sender's account can speak for the
/// owner's agents, so a claim of another account leaves the message as its sender's plain text.
public enum PersonChatTrust {
    /// What an opened message becomes: its kind, and the agent or join line it carries when they are trusted.
    public static func resolve(_ body: PersonChatBody, sender: String, mine: Bool)
        -> (kind: PersonChatItem.Kind, author: PersonChatItem.Agent?, join: PersonChatItem.Join?, via: String?) {
        if let system = body.trustedSystem(sender: sender), system.event == "agentJoined" {
            return (.agentJoined, nil, .init(agent: system.agent, name: system.name, level: system.level, byMe: mine), nil)
        }
        if let share = body.trustedShare(sender: sender), share.event == .contactAdded {
            return (.contactAdded, nil, nil, share.via == "scan" ? "scan" : "link")
        }
        let author = body.trustedAuthor(sender: sender).map { PersonChatItem.Agent(agent: $0.agent, name: $0.name) }
        return (mine ? .mine : .theirs, author, nil, nil)
    }
}

/// An agent of the owner's the composer can @: its id (what a grant names) and the name people see.
public struct PersonChatAgentChoice: Identifiable, Equatable, Hashable, Sendable {
    public var id: String { agent }
    public var agent: String
    public var name: String
    /// What the agent does, in a few words: the second line of a share sheet row.
    public var line: String?
    /// The agent's avatar source, so its face is its own and not one made from its name.
    public var avatar: String?
    public init(agent: String, name: String, line: String? = nil, avatar: String? = nil) {
        (self.agent, self.name, self.line, self.avatar) = (agent, name, line, avatar)
    }
    /// What goes after the @: the name without spaces, which the host takes as a handle.
    public var handle: String { name.split(whereSeparator: \.isWhitespace).joined() }
}

/// @-mentions the way the host reads them (serve/host/src/api/person_agents.rs `handles`, `position`): an agent's id, name,
/// name without spaces or first word, not followed by more of a word.
public enum PersonChatMentions {
    private static func handles(_ choice: PersonChatAgentChoice) -> [String] {
        let name = choice.name.trimmingCharacters(in: .whitespaces).lowercased()
        let words = name.split(whereSeparator: \.isWhitespace)
        return [choice.agent.lowercased(), name, words.joined(), words.first.map(String.init) ?? ""].filter { !$0.isEmpty }
    }

    private static func isWordChar(_ c: Character) -> Bool { (c.isASCII && (c.isLetter || c.isNumber)) || c == "_" }

    /// The agents `text` @-mentions, in the order they are first named.
    public static func agents(in text: String, among choices: [PersonChatAgentChoice]) -> [PersonChatAgentChoice] {
        let lower = text.lowercased()
        var found: [(Int, PersonChatAgentChoice)] = []
        for choice in choices {
            if let at = handles(choice).compactMap({ position(lower, $0) }).min() { found.append((at, choice)) }
        }
        return found.sorted { $0.0 < $1.0 }.map(\.1)
    }

    private static func position(_ lower: String, _ handle: String) -> Int? {
        let needle = "@" + handle
        var from = lower.startIndex
        while let r = lower.range(of: needle, range: from..<lower.endIndex) {
            if lower[r.upperBound...].first.map({ !isWordChar($0) }) ?? true { return lower.distance(from: lower.startIndex, to: r.lowerBound) }
            from = r.upperBound
        }
        return nil
    }

    /// The word being typed after a trailing @ ("@arc" gives "arc"), nil when the text doesn't end in one.
    public static func partial(of text: String) -> String? {
        guard let at = text.lastIndex(of: "@") else { return nil }
        if at != text.startIndex, !text[text.index(before: at)].isWhitespace { return nil }
        let tail = text[text.index(after: at)...]
        return tail.contains(where: \.isWhitespace) ? nil : String(tail)
    }

    /// The agents the trailing "@arc" could mean.
    public static func suggestions(for text: String, among choices: [PersonChatAgentChoice]) -> [PersonChatAgentChoice] {
        guard let partial = partial(of: text)?.lowercased() else { return [] }
        return choices.filter { partial.isEmpty || handles($0).contains { $0.hasPrefix(partial) } }
    }

    /// `text` with "@name " at the end, replacing a trailing "@arc" the person was typing.
    public static func inserting(_ choice: PersonChatAgentChoice, into text: String) -> String {
        var base = text
        if partial(of: text) != nil, let at = text.lastIndex(of: "@") { base = String(text[..<at]) }
        let space = base.isEmpty || base.last?.isWhitespace == true ? "" : " "
        return base + space + "@" + choice.handle + " "
    }
}

/// What this phone keeps for one contact.
public struct PersonChatState: Codable, Equatable, Sendable {
    public var items: [PersonChatItem] = []
    /// The last contact epoch and liveness seen, to tell a fresh end or undo from one already noted.
    public var lastEpoch: Int64?
    public var lastLive: Bool?
    /// The other person's device keys (and `computer:<id>`) the last time the directory was read; nil before the first read.
    public var knownOther: [String]?
    /// The newest directory seen: opens a message that arrives after the contact ended.
    public var directory: ContactDirectory?
    /// Messages up to this time have been read.
    public var readThrough: Int64 = 0
    public var draft: String = ""
    /// The invited person deleted this chat while it was ended; it returns when the contact is live at a newer epoch.
    public var hiddenAtEpoch: Int64?
    /// Shares not yet answered by the owner's Mac, oldest first (`ShareOutboxRow`). Optional so older files still read.
    public var outbox: [ShareOutboxRow]?

    public init() {}
}

/// Everything on disk: the contact states by id.
public struct PersonChatSnapshot: Codable, Equatable, Sendable {
    public var contacts: [String: PersonChatState] = [:]
    public init() {}
}

/// Where the snapshot lives. `save` returns only once the data is on disk: the store acks the cloud after it.
public protocol PersonChatDisk: Sendable {
    func load() -> PersonChatSnapshot
    func save(_ snapshot: PersonChatSnapshot) throws
}

/// The snapshot as one JSON file, replaced atomically.
public struct PersonChatFile: PersonChatDisk {
    let url: URL

    public init(url: URL) { self.url = url }

    /// `<Application Support>/PersonChats/<context id>.json`.
    public init(contextID: String) {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        self.init(url: base.appending(path: "PersonChats").appending(path: "\(contextID).json"))
    }

    /// Signing out forgets the account's chats on this phone.
    public static func erase(contextID: String) { try? FileManager.default.removeItem(at: PersonChatFile(contextID: contextID).url) }

    public func load() -> PersonChatSnapshot {
        (try? Data(contentsOf: url)).flatMap { try? JSONDecoder().decode(PersonChatSnapshot.self, from: $0) } ?? PersonChatSnapshot()
    }

    public func save(_ snapshot: PersonChatSnapshot) throws {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try JSONEncoder().encode(snapshot).write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
}
