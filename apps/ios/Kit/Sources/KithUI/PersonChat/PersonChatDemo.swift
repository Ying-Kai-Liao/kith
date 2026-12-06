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
    public static var isPeopleAdded: Bool { name == "people-added-line" || name == "people-added-chat" || name == "people-added-banner" }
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
    @MainActor
    public static func peopleAddedStore() -> PersonChatStore {
        let id = peopleAddedContactId
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let contact = Contact(contactId: id, other: ContactPerson(userId: id, name: "Ben"), role: .inviter, epoch: 1, base: 0, live: true)
        var state = PersonChatState()
        // people-added-chat is the adder's side: Kai just added Ben, nothing said yet.
        state.items = name == "people-added-chat" ? [
            PersonChatItem(id: "m0", contactId: id, kind: .addedByMe, text: "link", at: now - 5_000, epoch: 1),
        ] : [
            PersonChatItem(id: "m1", contactId: id, kind: .contactAdded, text: "link", at: now - 120_000, epoch: 1),
            PersonChatItem(id: "m2", contactId: id, kind: .theirs, text: "Hey Kai, it's Ben. Saved your code from the link.", at: now - 60_000, epoch: 1),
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
        let ask = "The expo went well. Three HR buyers asked the same thing: can the monthly report come out as a PDF for their welfare committee?"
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
#endif
