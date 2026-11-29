import KithKit
import Foundation

/// One line of a person chat: a message, or a system line (removed, added back, a new device, one that couldn't be read).
public struct PersonChatItem: Codable, Identifiable, Equatable, Sendable {
    public enum Kind: String, Codable, Sendable {
        case mine, theirs, unreadable
        case removedByMe, removedByThem, addedBackByMe, addedBackByThem
        /// `text` is the platform ("iPhone"); `computer` says it is a computer.
        case newDevice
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

    public init(id: String, contactId: String, kind: Kind, text: String = "", at: Int64, epoch: Int64 = 0, delivery: Delivery? = nil,
                computer: Bool = false) {
        self.id = id
        self.contactId = contactId
        self.kind = kind
        self.text = text
        self.at = at
        self.epoch = epoch
        self.delivery = delivery
        self.computer = computer
    }

    public var isMessage: Bool { kind == .mine || kind == .theirs }
    public var isSystem: Bool { !isMessage && kind != .unreadable }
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
