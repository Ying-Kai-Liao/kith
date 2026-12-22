import KithKit
import Foundation
import Observation

/// What the store asks of the cloud; `CloudClient` answers it, a fake does in tests.
public protocol PersonChatCloud: Sendable {
    func listContacts() async throws -> [Contact]
    func sendPersonChat(_ contactId: String, _ message: PcSend) async throws -> PcSent
    func pcInbox(after: String?) async throws -> PcInbox
    func pcAck(_ msgIds: [String]) async throws
    func endContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged
    func undoEndContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged
    func setContactMute(_ contactId: String, muted: Bool) async throws -> Contact
}

extension CloudClient: PersonChatCloud {}

/// This device's keys for person chats; `PersonChatCodec` answers it.
public protocol PersonChatSealer: Sendable {
    var userId: String { get }
    var hasBoxKey: Bool { get }
    func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory) throws -> PcSend
    func open(_ item: PcInboxItem, directory: ContactDirectory?) throws -> PersonChatBody
    /// A message whose system slot carries a sharing event. The default can't seal one.
    func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory,
              share: HostContract.ShareSystemEvent) throws -> PcSend
}

extension PersonChatSealer {
    public func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory,
                     share: HostContract.ShareSystemEvent) throws -> PcSend {
        throw PersonChatCodec.Failure.badBody
    }
}

extension PersonChatCodec: PersonChatSealer {}

/// Every person-chat message this phone has (phase4a-build.md §5.1). It collects the device's queue in the cloud on
/// launch, on foreground and on pull-to-refresh, opens each message, writes it to disk and only then acks it: an ack
/// the cloud has acted on is a message it no longer holds, so nothing is acked before it is safe here.
@MainActor
@Observable
public final class PersonChatStore {
    /// The cloud's body limit is 64 KiB of sealed text; 4,000 characters stays well under it.
    public static let characterLimit = 4000

    public private(set) var contacts: [Contact] = []
    /// `listContacts` has answered once. Until then, and without a box key, person chats show nothing.
    public private(set) var contactsLoaded = false
    private(set) var snapshot: PersonChatSnapshot
    /// The last person-chat error for the screen's footnote.
    public var error: String?
    /// A message the chat scrolls to when it opens (her Work's row names the newest line she is shown); the chat clears it.
    public var focus: String?
    /// The message each chat's box is replying to (its id): the quote card shows over the box, and the next send goes out
    /// with it (`ReplyQuote.compose`). Sending or a cancel clears it.
    public var replyTo: [String: String] = [:]

    /// Someone just added this account by code ("Ben added you · You can message each other now"): shown once, as a
    /// banner, then cleared by Message, a timeout or the next one. Only a believed contactAdded line sets it.
    public var addedBanner: AddedBanner?

    public struct AddedBanner: Equatable, Sendable {
        public var contactId: String
        public var name: String
        public init(contactId: String, name: String) { self.contactId = contactId; self.name = name }
    }

    let cloud: any PersonChatCloud
    let sealer: any PersonChatSealer
    let disk: any PersonChatDisk
    let now: @Sendable () -> Date
    let newMsgId: @Sendable () -> String
    /// Waits between send tries; tests make it instant.
    let pause: @Sendable (Duration) async -> Void
    var sending: Set<String> = []
    private var collecting = false
    /// Told of every fresh contact list, so the notification extension can name a sender.
    public var onContacts: (([Contact]) -> Void)?
    /// The owner's computer that keeps this chat, or nil (the invited person's phone, or no computer online). It runs the
    /// agents, so a message that @'s one goes through it and not straight to the cloud.
    public var hostFor: (@MainActor (_ contactId: String) async -> (any PersonChatHost)?)?
    /// The signed-in account's own agents the composer can @; empty when it owns none. A connection is mutual, so this has
    /// nothing to do with who added whom.
    public var mentionable: [PersonChatAgentChoice] = []
    /// What the computer last said about the agents of each chat: agent id to its row.
    public internal(set) var agents: [String: [String: HostContract.PersonChatAgent]] = [:]
    var levelCalls: Set<String> = []
    /// A new id for a share: its `requestId` makes every retry the same share. Tests fix it.
    var newRequestId: @Sendable () -> String = { UUID().uuidString }
    /// Shares being sent now, by request id, so a double tap or a reconnect doesn't send one twice at once.
    var shareSending: Set<String> = []
    /// Finds the computer that can share into a contact's chat, for sends that don't come from its own screen (the outbox
    /// retry), or why none can: the outcome's reason becomes the row's reason code.
    public var shareHost: (@MainActor (_ contactId: String) async -> ShareHostOutcome)?
    /// The owner's agents a share sheet can offer; set by the screen that knows the computers, empty for the invited person.
    public var shareable: [PersonChatAgentChoice] = []

    /// Whether this account owns agents it could share or @ here. Ownership is the safety line, not the contact's role: no
    /// agents means no share entry (no dead button), whichever side added whom.
    public var ownsAgents: Bool { !shareable.isEmpty || !mentionable.isEmpty }

    public init(cloud: any PersonChatCloud, sealer: any PersonChatSealer, disk: any PersonChatDisk,
                now: @escaping @Sendable () -> Date = { .now },
                newMsgId: @escaping @Sendable () -> String = PersonChatStore.freshMsgId,
                pause: @escaping @Sendable (Duration) async -> Void = { try? await Task.sleep(for: $0) }) {
        self.cloud = cloud
        self.sealer = sealer
        self.disk = disk
        self.now = now
        self.newMsgId = newMsgId
        self.pause = pause
        var loaded = disk.load()
        // A send the app was closed in the middle of never reached the cloud as far as it knows: "Not sent · Retry".
        for (id, var state) in loaded.contacts {
            for i in state.items.indices where state.items[i].delivery == .sending || state.items[i].delivery == .waiting {
                state.items[i].delivery = .failed
            }
            loaded.contacts[id] = state
        }
        snapshot = loaded
    }

    /// Person chats are shown only once the cloud has answered and this device can read them.
    /// `pm_` and 16 random bytes as 22 base64url characters: the shape the cloud accepts.
    public static let freshMsgId: @Sendable () -> String = {
        let bytes = (0..<16).map { _ in UInt8.random(in: .min ... .max) }
        let text = Data(bytes).base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
        return "pm_" + text
    }

    public var ready: Bool { contactsLoaded && sealer.hasBoxKey }

    var nowMs: Int64 { Int64(now().timeIntervalSince1970 * 1000) }

    public func contact(_ id: String) -> Contact? { contacts.first { $0.contactId == id } }

    /// The Notifications switch on a person's page: the cloud holds it (all this account's phones), and the switch shows
    /// what the cloud last said, so a failed call leaves it where it was.
    public func setMuted(_ contactId: String, _ muted: Bool) async {
        error = nil
        do {
            let fresh = try await cloud.setContactMute(contactId, muted: muted)
            if let i = contacts.firstIndex(where: { $0.contactId == contactId }) { contacts[i] = fresh }
        } catch {
            self.error = "Couldn't change notifications. Try again"
        }
    }

    public func state(_ id: String) -> PersonChatState { snapshot.contacts[id] ?? PersonChatState() }

    public func items(_ id: String) -> [PersonChatItem] { state(id).items.sorted { ($0.at, $0.id) < ($1.at, $1.id) } }

    /// Writes the snapshot. A failed write is the caller's to handle: nothing is acked after it.
    @discardableResult
    func persist() -> Bool {
        do {
            try disk.save(snapshot)
            return true
        } catch {
            self.error = "Couldn't save messages on this device."
            return false
        }
    }

    func mutate(_ id: String, _ change: (inout PersonChatState) -> Void) {
        var state = snapshot.contacts[id] ?? PersonChatState()
        change(&state)
        snapshot.contacts[id] = state
    }

    /// Adds the item unless one with that id is there; a system line's id names its event, so it is noted once.
    @discardableResult
    func add(_ item: PersonChatItem) -> Bool {
        guard !state(item.contactId).items.contains(where: { $0.id == item.id }) else { return false }
        mutate(item.contactId) { $0.items.append(item) }
        return true
    }

    // MARK: refresh

    /// Launch, foreground and pull-to-refresh: the contacts, then the queue, then whatever waited for a network.
    public func refresh() async {
        await loadContacts()
        await collect()
        await resendWaiting()
        await flushShareOutbox()
    }

    public func loadContacts() async {
        guard sealer.hasBoxKey else { return }
        do {
            let fresh = try await cloud.listContacts()
            contacts = fresh
            contactsLoaded = true
            onContacts?(fresh)
            for contact in fresh { reconcile(contact) }
            persist()
        } catch {
            // Offline or a busy cloud: what is on the phone stays, and chats stay hidden until the first answer.
        }
    }

    /// Notes what changed about a contact since this phone last looked: an end, an undo, a new device on the other side.
    func reconcile(_ contact: Contact) {
        let id = contact.contactId
        let first = snapshot.contacts[id] == nil
        let name = PersonChatNames.display(contact)
        let was = state(id)
        if !contact.live {
            let by: PersonChatItem.Kind = contact.endedBy == .me ? .removedByMe : .removedByThem
            add(PersonChatItem(id: "end-\(contact.epoch)", contactId: id, kind: by, text: name, at: contact.endedAt ?? nowMs, epoch: contact.epoch))
        } else if let lastLive = was.lastLive, !lastLive, let last = was.lastEpoch, contact.epoch > last {
            let by: PersonChatItem.Kind = contact.role == .inviter ? .addedBackByMe : .addedBackByThem
            add(PersonChatItem(id: "back-\(contact.epoch)", contactId: id, kind: by, text: name, at: nowMs, epoch: contact.epoch))
        }
        mutate(id) { state in
            if contact.live, let hidden = state.hiddenAtEpoch, contact.epoch > hidden { state.hiddenAtEpoch = nil }
            state.lastEpoch = contact.epoch
            state.lastLive = contact.live
            if let directory = contact.directory { state.directory = directory }
        }
        if let directory = contact.directory { noteDevices(of: contact, in: directory, firstSight: first) }
    }

    private func noteDevices(of contact: Contact, in directory: ContactDirectory, firstSight: Bool) {
        let id = contact.contactId
        let theirs = directory.devices.filter { $0.userId == contact.other.userId }
        let theirComputers = directory.computers.filter { $0.userId == contact.other.userId }
        let keys = theirs.map(\.key) + theirComputers.map { "computer:\($0.computerId)" }
        defer { mutate(id) { $0.knownOther = keys } }
        guard let known = state(id).knownOther, !firstSight else { return }
        let name = PersonChatNames.display(contact)
        for d in theirs where !known.contains(d.key) {
            add(PersonChatItem(id: "dev-\(d.key)", contactId: id, kind: .newDevice, text: PersonChatNames.platform(d.platform),
                               at: min(d.addedAt, nowMs), epoch: contact.epoch))
        }
        for c in theirComputers where !known.contains("computer:\(c.computerId)") {
            add(PersonChatItem(id: "dev-computer:\(c.computerId)", contactId: id, kind: .newDevice, text: name, at: nowMs,
                               epoch: contact.epoch, computer: true))
        }
    }

    // MARK: collect

    /// Pulls this device's queue. Each page is opened, written to disk, and only then acked.
    public func collect() async {
        guard sealer.hasBoxKey, !collecting else { return }
        collecting = true
        defer { collecting = false }
        // Bounded: a cloud that keeps answering rows after they were acked would otherwise loop for ever.
        for _ in 0..<20 {
            guard let page = try? await cloud.pcInbox(after: nil), !page.messages.isEmpty else { return }
            for item in page.messages { take(item) }
            // The write comes first. If it fails nothing is acked, and the cloud hands the same rows over next time.
            guard persist() else { return }
            do { try await cloud.pcAck(page.messages.map(\.msgId)) } catch { return }
        }
    }

    /// Opens one inbox row into the snapshot (not yet on disk). A row that can't be opened is kept as unreadable.
    func take(_ item: PcInboxItem) {
        let directory = contact(item.contactId)?.directory ?? state(item.contactId).directory
        let mine = item.senderUserId == sealer.userId
        if let body = try? sealer.open(item, directory: directory) {
            // A sharing event is a card line when it is believed; otherwise its text shows like any message.
            if let event = body.share, ShareCardTrust.isCardEvent(event.event), noteShare(event, item: item, mine: mine, directory: directory) { return }
            let seen = PersonChatTrust.resolve(body, sender: item.senderUserId, mine: mine)
            if seen.kind == .contactAdded && mine {
                // This account's own line about adding someone, back from the queue: the adder sees no "added you".
            } else if let i = state(item.contactId).items.firstIndex(where: { $0.id == item.msgId }) {
                // This phone's own message coming back from the queue: the cloud has it.
                mutate(item.contactId) { $0.items[i].delivery = mine ? .sent : $0.items[i].delivery }
            } else {
                // An agent's reply is sealed by the owner, so it reaches the owner's other phone as "mine" with nothing to retry.
                let fresh = add(PersonChatItem(id: item.msgId, contactId: item.contactId, kind: seen.kind, text: seen.via ?? body.text, at: item.createdAt,
                                               epoch: item.epoch, delivery: mine && seen.author == nil && seen.kind == .mine ? .sent : nil,
                                               author: seen.author, join: seen.join))
                // A row from before the phone was away is history, not news; a repeat is not fresh.
                if fresh, seen.kind == .contactAdded, now().timeIntervalSince1970 * 1000 - Double(item.createdAt) < 10 * 60_000 {
                    addedBanner = AddedBanner(contactId: item.contactId, name: contact(item.contactId).map { PersonChatNames.display($0) } ?? PersonChatNames.placeholder)
                }
            }
        } else {
            add(PersonChatItem(id: item.msgId, contactId: item.contactId, kind: .unreadable, at: item.createdAt, epoch: item.epoch))
        }
    }

    // MARK: reading state

    public func unread(_ id: String) -> Int {
        let s = state(id)
        return s.items.filter { $0.kind == .theirs && $0.at > s.readThrough }.count
    }

    public func markRead(_ id: String) {
        guard let newest = state(id).items.filter({ $0.kind == .theirs }).map(\.at).max(), newest > state(id).readThrough else { return }
        mutate(id) { $0.readThrough = newest }
        persist()
    }

    public func draft(_ id: String) -> String { state(id).draft }

    public func setDraft(_ text: String, for id: String) {
        guard state(id).draft != text else { return }
        mutate(id) { $0.draft = text }
        persist()
    }
}

#if DEBUG
extension PersonChatStore {
    /// The demo screens (`-kithDemoScreens person-agents-*`) have no cloud to ask: the contacts are set directly.
    func seedDemo(contacts: [Contact]) {
        self.contacts = contacts
        contactsLoaded = true
    }

    func seedDemoAgents(_ levels: [String: String], in contactId: String) {
        agents[contactId] = levels.reduce(into: [:]) { $0[$1.key] = HostContract.PersonChatAgent(agent: $1.key, name: $1.key, level: $1.value, joinedAt: 0) }
    }
}
#endif
