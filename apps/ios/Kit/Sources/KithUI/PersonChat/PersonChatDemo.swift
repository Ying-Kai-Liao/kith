#if DEBUG
import KithKit
import Foundation

/// The `person-agents-owner` and `person-agents-invitee` demos: Kai's chat with Jasmine, and Jasmine's with Kai, after
/// Kai @'d architect (ask) and coder (work). The spec is real/pp_pages.py `pp:jasmine` and `jv:kai`. No host, no cloud.
extension DemoScreens {
    public static var isPersonAgents: Bool { name?.hasPrefix("person-agents-") == true }
    public static var personAgentsContactId: String { name == "person-agents-owner" ? "jasmine" : "kai" }
}

extension DemoScreens {
    /// The `people-share-*` shots, and the agent page's `share-sheet` and `share-link`, which list the people added.
    public static var isPeopleShare: Bool {
        name?.hasPrefix("people-share-") == true || name?.hasPrefix("share-accounts-") == true || name?.hasPrefix("share-routines-") == true || name == "person-accounts" || name == "person-mute" || name == "person-muted" || name == "share-sheet" || name == "share-link"
    }
    public static let peopleShareContactId = "ben"
    /// The two shots seen from the other account: Kai's chat with the share card to open, and the stopped one.
    static var peopleShareReceiver: Bool { name == "people-share-receiver" || name == "people-share-stopped" }
}

extension DemoScreens {
    public static var isPeopleAdded: Bool { name?.hasPrefix("people-added-") == true }
    public static let peopleAddedContactId = "ben"
}

private struct DemoCloud: PersonChatCloud {
    let contacts: [Contact]
    func listContacts() async throws -> [Contact] { contacts }
    func sendPersonChat(_ contactId: String, _ message: PcSend) async throws -> PcSent { throw URLError(.notConnectedToInternet) }
    func pcInbox(after: String?) async throws -> PcInbox { PcInbox(messages: []) }
    func pcAck(_ msgIds: [String]) async throws {}
    func endContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged { throw URLError(.notConnectedToInternet) }
    func undoEndContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged { throw URLError(.notConnectedToInternet) }
    func setContactMute(_ contactId: String, muted: Bool) async throws -> Contact {
        guard var contact = contacts.first(where: { $0.contactId == contactId }) else { throw URLError(.badServerResponse) }
        contact.muted = muted
        return contact
    }
}

private struct DemoSealer: PersonChatSealer {
    var userId: String { "demo" }
    var hasBoxKey: Bool { true }
    func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory) throws -> PcSend { throw PersonChatCodec.Failure.noBoxKey }
    func open(_ item: PcInboxItem, directory: ContactDirectory?) throws -> PersonChatBody { throw PersonChatCodec.Failure.badBody }
}

private struct DemoDisk: PersonChatDisk {
    let snapshot: PersonChatSnapshot
    func load() -> PersonChatSnapshot { snapshot }
    func save(_ snapshot: PersonChatSnapshot) throws {}
}

extension DemoScreens {
    /// The `people-added-line` demo: Kai's chat with Ben, who added Kai from a link ("Ben added you · From your link").
    /// `people-added-line-nameless` is the same chat before Ben has any name.
    @MainActor
    public static func peopleAddedStore() -> PersonChatStore {
        let id = peopleAddedContactId
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let nameless = name == "people-added-line-nameless"
        let contact = Contact(contactId: id, other: ContactPerson(userId: id, name: nameless ? nil : "Ben"), role: .inviter, epoch: 1, base: 0, live: true)
        var state = PersonChatState()
        // people-added-chat is the adder's side: Kai just added Ben, nothing said yet.
        state.items = name == "people-added-chat" ? [
            PersonChatItem(id: "m0", contactId: id, kind: .addedByMe, text: "link", at: now - 5_000, epoch: 1),
        ] : [
            PersonChatItem(id: "m1", contactId: id, kind: .contactAdded, text: "link", at: now - 120_000, epoch: 1),
            PersonChatItem(id: "m2", contactId: id, kind: .theirs, text: nameless ? "Hey Kai, saved your code from the link." : "Hey Kai, it's Ben. Saved your code from the link.", at: now - 60_000, epoch: 1),
        ]
        state.lastEpoch = 1
        state.lastLive = true
        state.readThrough = now
        var snapshot = PersonChatSnapshot()
        snapshot.contacts[id] = state
        let store = PersonChatStore(cloud: DemoCloud(contacts: [contact]), sealer: DemoSealer(), disk: DemoDisk(snapshot: snapshot))
        store.seedDemo(contacts: [contact])
        // people-added-banner: Ben has just added Kai, who is looking at his own code.
        if name == "people-added-banner" { store.addedBanner = .init(contactId: id, name: "Ben") }
        return store
    }

    /// The `reply-person-sent` demo: Kai's chat with Ben, where Ben's last message is a quoted reply as `ReplyQuote.compose` sends it.
    /// `reply-person-composer`: the same chat before that message, with Reply picked on Ben's first one.
    @MainActor
    public static func replyPersonStore(composer: Bool = false) -> PersonChatStore {
        let id = "ben"
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let contact = Contact(contactId: id, other: ContactPerson(userId: id, name: "Ben"), role: .inviter, epoch: 1, base: 0, live: true)
        let mine = "Almost there. I am fixing the last chart."
        var state = PersonChatState()
        state.items = composer ? [
            PersonChatItem(id: "m1", contactId: id, kind: .theirs, text: "Are the slides ready for Friday?", at: now - 300_000, epoch: 1),
            PersonChatItem(id: "m2", contactId: id, kind: .mine, text: mine, at: now - 240_000, epoch: 1, delivery: .sent),
        ] : [
            PersonChatItem(id: "m1", contactId: id, kind: .theirs, text: "Are the slides ready for Friday?", at: now - 300_000, epoch: 1),
            PersonChatItem(id: "m2", contactId: id, kind: .mine, text: mine, at: now - 240_000, epoch: 1, delivery: .sent),
            PersonChatItem(id: "m3", contactId: id, kind: .theirs, text: ReplyQuote.compose(quote: mine, text: "Great. Send the slides over once the chart is done."),
                           at: now - 60_000, epoch: 1),
        ]
        state.lastEpoch = 1
        state.lastLive = true
        state.readThrough = now
        var snapshot = PersonChatSnapshot()
        snapshot.contacts[id] = state
        let store = PersonChatStore(cloud: DemoCloud(contacts: [contact]), sealer: DemoSealer(), disk: DemoDisk(snapshot: snapshot))
        store.seedDemo(contacts: [contact])
        if composer { store.replyTo[id] = "m1" }
        return store
    }

    /// The chat store of the demo: one live contact with the spec's conversation.
    @MainActor
    public static func personAgentsStore() -> PersonChatStore {
        let owner = name == "person-agents-owner"
        let id = personAgentsContactId
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let contact = Contact(contactId: id, other: ContactPerson(userId: id, name: owner ? "Jasmine" : "Kai"), role: owner ? .inviter : .invitee,
                              epoch: 1, base: 0, live: true)
        var n: Int64 = 0
        func at() -> Int64 { n += 1; return now - (20 - n) * 60_000 }
        func line(_ kind: PersonChatItem.Kind, _ text: String, author: PersonChatItem.Agent? = nil, join: PersonChatItem.Join? = nil) -> PersonChatItem {
            let sent: PersonChatItem.Delivery? = kind == .mine && author == nil ? .sent : nil
            return PersonChatItem(id: "m\(n + 1)", contactId: id, kind: kind, text: text, at: at(), epoch: 1, delivery: sent, author: author, join: join)
        }
        let architect = PersonChatItem.Agent(agent: "architect", name: "architect")
        let coder = PersonChatItem.Agent(agent: "coder", name: "coder")
        let ask = "The expo went well. Three HR buyers asked the same thing: can the monthly report come out as a PDF for the welfare committee?"
        let plan = "Small. The monthly report already exists on the dashboard; a PDF is one new route and a button. Groups under 3 people stay hidden, as on screen. About a day with tests."
        // What the owner's account sealed (me on Kai's phone, them on Jasmine's) and what Jasmine sealed.
        let kai: PersonChatItem.Kind = owner ? .mine : .theirs
        let jasmine: PersonChatItem.Kind = owner ? .theirs : .mine
        var items = [
            line(jasmine, ask),
            line(jasmine, "Could we have it for the 5 Dec demo?"),
            line(kai, "Should be easy. @architect how big is this?"),
            line(.agentJoined, "architect joined", join: .init(agent: "architect", name: "architect", level: "ask")),
            line(kai, plan, author: architect),
            line(kai, "@coder build it on demo"),
            line(.agentJoined, "coder joined", join: .init(agent: "coder", name: "coder", level: "work")),
            line(kai, "It's on demo: HR → Reports → Download PDF.", author: coder),
            line(jasmine, "Perfect. Let's get the video team on the demo too."),
        ]
        // The agent's reply and the join line are the owner's own account's words either way.
        items = items.map { item in var i = item; if i.kind == .agentJoined || i.author != nil { i.delivery = nil }; return i }
        var snapshot = PersonChatSnapshot()
        var state = PersonChatState()
        state.items = items
        state.lastEpoch = 1
        state.lastLive = true
        state.readThrough = now
        snapshot.contacts[id] = state
        let store = PersonChatStore(cloud: DemoCloud(contacts: [contact]), sealer: DemoSealer(), disk: DemoDisk(snapshot: snapshot))
        store.seedDemo(contacts: [contact])
        if owner {
            store.mentionable = [PersonChatAgentChoice(agent: "architect", name: "architect"), PersonChatAgentChoice(agent: "coder", name: "coder"),
                                 PersonChatAgentChoice(agent: "designer", name: "designer")]
            store.seedDemoAgents(["architect": "ask", "coder": "work"], in: id)
        }
        return store
    }
}

extension DemoScreens {
    /// The `crew-people` demo's chats: Ben and Jasmine are code contacts with no host person, so only the chat list knows them
    /// ("No messages yet"). The People chip must list them next to the host people.
    @MainActor
    public static func crewPeopleStore() -> PersonChatStore {
        let contacts = [("ben", "Ben"), ("jasmine", "Jasmine")].map {
            Contact(contactId: $0.0, other: ContactPerson(userId: $0.0, name: $0.1, email: nil), role: .inviter, epoch: 1, base: 0, live: true)
        }
        let store = PersonChatStore(cloud: DemoCloud(contacts: contacts), sealer: DemoSealer(), disk: DemoDisk(snapshot: PersonChatSnapshot()))
        store.seedDemo(contacts: contacts)
        return store
    }
}

extension DemoScreens {
    /// The `people-share-*` demos: Kai's chat with Ben (the share sheet, the card he sent, Ben's opening of it, the card waiting for a
    /// sleeping Mac), or Ben's side of it (the card Kai sent, then stopped). No host, no cloud.
    @MainActor
    public static func peopleShareStore() -> PersonChatStore {
        let receiver = peopleShareReceiver
        let id = peopleShareContactId
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        func contact(_ id: String, _ name: String, email: String? = nil) -> Contact {
            Contact(contactId: id, other: ContactPerson(userId: id, name: name, email: email), role: receiver ? .invitee : .inviter, epoch: 1, base: 0, live: true)
        }
        var contacts = receiver ? [contact(id, "Kai")]
            : [contact(id, "Ben", email: "ben.r@icloud.com"), contact("jasmine", "Jasmine"), contact("maya", "Maya")]
        if name == "person-muted" { contacts[0].muted = true }
        if name == "people-share-removed" {
            // Kai removed Ben: the sheet says so and offers Add back.
            contacts[0].live = false
            contacts[0].endedBy = .me
            contacts[0].mayUndo = true
            contacts[0].endedAt = now - 60_000
        }
        if name == "people-share-deleted" {
            // The other side deleted the account: the system ended the contact and no name is left.
            contacts[0] = Contact(contactId: id, other: ContactPerson(userId: id), role: .inviter, epoch: 1, base: 0, live: false)
            contacts[0].endedBy = .system
            contacts[0].endedAt = now - 60_000
        }
        let designer = HostContract.ShareEventAgent(agent: "designer", name: "Designer", level: .ask, line: "Layouts, colours and type")
        var state = PersonChatState()
        state.lastEpoch = 1
        state.lastLive = true
        state.readThrough = now
        switch name {
        case "people-share-owner", "people-share-opened":
            state.items = [
                PersonChatItem(id: "m0", contactId: id, kind: .addedByMe, text: "scan", at: now - 600_000, epoch: 1),
                PersonChatItem(id: ShareCard.itemId("sc_demo"), contactId: id, kind: .shareCard, at: now - 300_000, epoch: 1,
                               share: ShareCard(card: "sc_demo", ownerSide: true, agents: [designer])),
            ]
            if name == "people-share-opened" { state.items[1].share?.openedAt = now - 120_000 }
        case "people-share-deleted":
            state.items = [
                PersonChatItem(id: "m0", contactId: id, kind: .theirs, text: "See you on Friday.", at: now - 600_000, epoch: 1),
                PersonChatItem(id: "m1", contactId: id, kind: .mine, text: "I'll bring the menu draft.", at: now - 300_000, epoch: 1, delivery: .sent),
                PersonChatItem(id: "end-1", contactId: id, kind: .removedByThem, text: PersonChatNames.deleted, at: now - 60_000, epoch: 1),
            ]
        case "people-share-receiver", "people-share-stopped":
            var card = ShareCard(card: "sc_demo", ownerSide: false, agents: [designer], computerId: "demo", inviteId: "inv_demo", token: "demo_token_1234")
            if name == "people-share-stopped" { card.stoppedAgents = ["designer"] }
            state.items = [
                PersonChatItem(id: "m0", contactId: id, kind: .contactAdded, text: "scan", at: now - 600_000, epoch: 1),
                PersonChatItem(id: ShareCard.itemId("sc_demo"), contactId: id, kind: .shareCard, at: now - 300_000, epoch: 1, share: card),
            ]
        case "people-share-outbox", "people-share-outbox-removed", "people-share-outbox-why":
            state.items = [PersonChatItem(id: "m0", contactId: id, kind: .addedByMe, text: "scan", at: now - 600_000, epoch: 1)]
            state.outbox = [ShareOutboxRow(requestId: "demo", contactId: id, userId: id, agents: [.init(agent: "designer", name: "Designer", level: .ask)],
                                           at: now - 5_000, refusal: name == "people-share-outbox-removed" ? "removed" : nil,
                                           reason: name == "people-share-outbox-why" ? "dropped" : nil)]
        default:
            // The person page reads "Added 6 Dec"; the other shots just added Ben.
            let added = name == "people-share-person" || name == "person-accounts" ? Int64(1_796_551_200_000) : now - 5_000
            state.items = [PersonChatItem(id: "m0", contactId: id, kind: .addedByMe, text: "scan", at: added, epoch: 1)]
        }
        var snapshot = PersonChatSnapshot()
        snapshot.contacts[id] = state
        let store = PersonChatStore(cloud: DemoCloud(contacts: contacts), sealer: DemoSealer(), disk: DemoDisk(snapshot: snapshot))
        store.seedDemo(contacts: contacts)
        store.shareable = [PersonChatAgentChoice(agent: "designer", name: "Designer", line: "Layouts, colours and type"),
                           PersonChatAgentChoice(agent: "video", name: "Video", line: "Cuts reels from clips"),
                           PersonChatAgentChoice(agent: "coder", name: "Coder", line: "Fixes code in your repos"),
                           PersonChatAgentChoice(agent: "product-lead", name: "Product lead", line: "Plans and backlog")]
        return store
    }
}
#endif
