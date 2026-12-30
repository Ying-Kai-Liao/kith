import KithKit
import KithUI
import SwiftUI
import os

private let bindLog = Logger(subsystem: Bundle.main.bundleIdentifier ?? "Kith", category: "PersonChat")

extension View {
    /// Hands the account's person chats to everything below, when it has any.
    @ViewBuilder func personChats(_ store: PersonChatStore?) -> some View {
        if let store { environment(store) } else { self }
    }
}

/// A person chat pushed over Crew. The header opens the person page for the side that owns agents, the contact sheet for
/// the other side.
struct PersonChatScreen: View {
    let contactId: String
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?
    @Environment(AccountStore.self) private var accounts
    @State private var showPage = false
    @State private var crewPeople = CrewPeople()
    @State private var opener = ShareOpenModel()
    @Environment(AppStore.self) private var app

    var body: some View {
        if let chats, let contact = chats.contact(contactId) {
            PersonChatView(store: chats, contactId: contactId, subline: subline(contact), agentAccess: agentAccess(contact),
                           shareOpening: shareOpening(chats, contact),
                           openPage: { showPage = true }, back: { accounts.selection = nil })
                .kithSheet(isPresented: $showPage) { page(contact) }
                .task(id: ownedStores.count) {
                    guard !ownedStores.isEmpty else { return }
                    await crewPeople.load(ownedStores)
                    chats.shareable = ShareAgents.choices(ownedStores)
                    await bindComputer(chats)
                    await chats.flushShareOutbox()
                }
                // While this chat is open a waiting share keeps being tried; leaving the screen cancels it.
                .task(id: ownedStores.count) {
                    guard !ownedStores.isEmpty else { return }
                    await chats.retryShareOutbox()
                }
        } else {
            VStack(spacing: 0) {
                ScreenHeader { BackButton { accounts.selection = nil } } title: { EmptyView() } trailing: { EmptyView() }
                Spacer()
            }
            .background(Palette.background)
            .hidesSystemNavigationBar()
        }
    }

    /// Open on a share card: the app joins the Mac if needed, opens the chat and tells the owner.
    private func shareOpening(_ chats: PersonChatStore, _ contact: Contact) -> ShareOpening {
        let name = PersonChatNames.display(contact)
        return ShareOpening(
            open: { card, agent in
                Task { await opener.open(card, agent: agent, contactId: contactId, ownerName: name, app: app, accounts: accounts, chats: chats) }
            },
            note: { opener.note($0) })
    }

    private var ownedStores: [BotStore] { accounts.ownedComputers.compactMap { accounts.store(for: $0.id) } }

    /// The listed person this contact is, and the computer that lists them.
    private func listed(_ contact: Contact) -> (store: BotStore, service: HostSharingService, person: HostPerson)? {
        for store in ownedStores {
            if let service = crewPeople.service(for: store.computer.id),
               let person = service.store.people.first(where: { PersonChatMatch.contact(for: $0, in: [contact]) != nil }) {
                return (store, service, person)
            }
        }
        return nil
    }

    /// The owner's computer that keeps this chat runs its agents: a message that @'s one goes through it, and the @ picker
    /// lists its agents. With several computers it is the one whose chat list has this contact.
    private func bindComputer(_ chats: PersonChatStore) async {
        #if DEBUG
        if DemoScreens.active { return }
        #endif
        for store in ownedStores where store.client != nil {
            // One owned computer keeps every chat: bind it without asking its list.
            if ownedStores.count > 1 {
                do {
                    guard let ids = try await store.client?.personChatContactIds(), ids.contains(contactId) else { continue }
                } catch {
                    bindLog.error("personChats failed while binding a computer: \(String(describing: error), privacy: .public)")
                    continue
                }
            }
            chats.hostFor = { [weak store] id in id == contactId ? store?.client : nil }
            chats.mentionable = store.bots.values.compactMap { bot in
                guard !bot.isGroup, let agent = bot.hqAgent, !agent.isEmpty else { return nil }
                return PersonChatAgentChoice(agent: agent, name: bot.name)
            }.sorted { $0.name < $1.name }
            await chats.loadAgents(contactId)
            return
        }
    }

    /// "Let her use it on her own": the agent joins her Crew, as a member for work and a guest for ask.
    private func agentAccess(_ contact: Contact) -> PersonChatAgentAccess? {
        guard !ownedStores.isEmpty else { return nil }
        return PersonChatAgentAccess(
            shared: { agent in listed(contact)?.person.agents[agent].map(ShareLevel.init(role:)) },
            share: { agent, level in
                guard let found = listed(contact) else { return false }
                return await found.service.store.setAccess(found.person.personId,
                                                          agents: SharingMap.agentsAfterSharing([agent], level: level, to: found.person),
                                                          projects: found.person.projects)
            })
    }

    /// "Uses architect, coder": the agents they hold, when the Mac's list is there to say.
    private func subline(_ contact: Contact) -> String? {
        guard !ownedStores.isEmpty else { return nil }
        guard let person = listed(contact)?.person else { return nil }
        let names = person.agents.keys.sorted()
        if names.isEmpty { return "Person" }
        let shown = names.prefix(2).joined(separator: ", ")
        return "Uses " + shown + (names.count > 2 ? " +\(names.count - 2)" : "")
    }

    @ViewBuilder private func page(_ contact: Contact) -> some View {
        if let found = listed(contact) {
            PersonPageView(personId: found.person.personId, people: found.service.store, store: found.store, contactId: contact.contactId)
        } else if let store = ownedStores.first {
            // The Mac's list can't name them: the page draws from the contact.
            PersonPageView(personId: "", people: PeopleStore(store: store), store: store, contactId: contact.contactId)
        } else {
            ContactSheet(contact: contact)
        }
    }
}

/// The side that owns no agents, looking at the one that does: who, and which devices their messages are sealed to.
struct ContactSheet: View {
    let contact: Contact
    @Environment(AccountStore.self) private var accounts: AccountStore?

    private var seed: String { accounts?.drawnSeed(userId: contact.other.userId, else: contact.contactId) ?? contact.other.userId }

    private var devices: [(label: String, icon: String, added: String)] {
        let theirs = contact.directory?.devices.filter { $0.userId == contact.other.userId } ?? []
        let computers = contact.directory?.computers.filter { $0.userId == contact.other.userId } ?? []
        return theirs.sorted { $0.addedAt < $1.addedAt }.map {
            (PersonChatNames.platform($0.platform), Self.icon($0.platform), "Added \(PersonChatTime.dayLabel(for: $0.addedAt))")
        } + computers.map { _ in ("Computer", "desktopcomputer", "") }
    }

    private static func icon(_ platform: String) -> String {
        switch platform.lowercased() {
        case "ios": "iphone"
        case "ipados": "ipad"
        case "macos", "mac": "laptopcomputer"
        case "web": "globe"
        default: "desktopcomputer"
        }
    }

    var body: some View {
        let name = PersonChatNames.display(contact)
        InnerPage(name, root: true, thing: true) {
            PersonFace(name: name, id: seed, size: 64)
        } context: {
            EmptyView()
        } content: {
            // No devices known: the section stays out, as before; an empty "Devices" would say something false.
            if !devices.isEmpty {
                PageSection("Devices") {
                    VStack(spacing: 0) {
                        ForEach(Array(devices.enumerated()), id: \.offset) { _, device in
                            PageRow(title: device.label, subtitle: device.added) { TileIcon(systemName: device.icon) }
                        }
                    }
                    PageFooter("Messages are encrypted to each of these. If you don't recognise one, ask \(PersonName.mention(name)).")
                }
                .padding(.top, 28)
            }
        }
    }
}

/// The owner's agents a share can offer, read from the bots each owned computer already has (so the list is there while a
/// Mac sleeps), and the computer that can take a share for a contact.
@MainActor
enum ShareAgents {
    static func choices(_ stores: [BotStore]) -> [PersonChatAgentChoice] {
        var seen = Set<String>()
        return stores.flatMap { $0.bots.values }.compactMap { bot -> PersonChatAgentChoice? in
            guard !bot.isGroup, let agent = bot.hqAgent, !agent.isEmpty, seen.insert(agent).inserted else { return nil }
            return PersonChatAgentChoice(agent: agent, name: bot.name, line: bot.description.isEmpty ? nil : bot.description,
                                         avatar: bot.avatarSource)
        }.sorted { $0.name < $1.name }
    }

    /// The owned computer online or connecting that takes a share for this contact, or why none does. Only the owner's own
    /// computers are asked (a guest's or a bot's never are): the share is owner-only on the Mac, which also refuses a contact
    /// it doesn't list. A computer still connecting counts: its call waits for the link, and the link is often ready before
    /// the first events arrive.
    static func host(for contactId: String, accounts: AccountStore) async -> ShareHostOutcome {
        #if DEBUG
        // A shot shows the row as the demo made it (the demo's Mac is "online", which would say it didn't answer).
        if DemoScreens.active { return .missing(reason: DemoScreens.name == "people-share-outbox-why" ? "dropped" : nil) }
        #endif
        return await ShareHostLookup.resolve(candidates(accounts), contactId: contactId)
    }

    static func candidates(_ accounts: AccountStore) -> [ShareHostCandidate] {
        accounts.ownedComputers.compactMap { computer in
            guard let store = accounts.store(for: computer.id), store.connection == .online || store.connection == .connecting,
                  let client = store.client else { return nil }
            return ShareHostCandidate(host: client, connecting: store.connection == .connecting) { try await client.personChatContactIds() }
        }
    }
}

/// Open on a share card, run from the receiver's chat. Already on that Mac: open the agent's chat. Not yet: join with the
/// invite on the card (the same join an invite link runs), then open it. A card with no usable invite asks the owner's Mac
/// for a new one. Then the owner is told once.
@MainActor @Observable
final class ShareOpenModel {
    private(set) var notes: [String: String] = [:]
    @ObservationIgnored private var running: Set<String> = []

    func note(_ card: String) -> String? { notes[card] }

    func open(_ card: ShareCard, agent: String, contactId: String, ownerName: String, app: AppStore, accounts: AccountStore,
              chats: PersonChatStore) async {
        guard running.insert(card.card).inserted else { return }
        defer { running.remove(card.card) }
        notes[card.card] = nil
        guard let computerId = card.computerId else {
            notes[card.card] = "Couldn't open it. Ask \(PersonName.mention(ownerName)) to share it again."
            return
        }
        if accounts.computers.contains(where: { $0.id == computerId }) {
            return await start(agent, on: computerId, card: card, contactId: contactId, accounts: accounts, chats: chats)
        }
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        guard let invite = card.invite(now: now) else {
            // A new phone, or an invite that ran out: the Mac sends the card again with a fresh one.
            notes[card.card] = "Asking \(PersonName.mention(ownerName))'s Mac…"
            _ = await chats.askReopen(card.card, in: contactId)
            return
        }
        notes[card.card] = "Joining…"
        let link = InviteLink(computerId: invite.computerId, inviteId: invite.inviteId, token: invite.token)
        let state = await InviteJoin.run(link, deps: AppInviteDeps(app: app)) { _ in }
        switch state.step {
        case .done:
            await start(agent, on: computerId, card: card, contactId: contactId, accounts: accounts, chats: chats)
        case .failed, .waiting:
            notes[card.card] = state.message ?? "Couldn't open it."
        default:
            notes[card.card] = nil
        }
    }

    private func start(_ agent: String, on computerId: ComputerID, card: ShareCard, contactId: String, accounts: AccountStore,
                       chats: PersonChatStore) async {
        // The computer's store arrives a moment after the join.
        var store = accounts.store(for: computerId)
        for _ in 0..<20 where store == nil {
            try? await Task.sleep(for: .milliseconds(300))
            store = accounts.store(for: computerId)
        }
        guard let store else {
            notes[card.card] = "Couldn't reach the computer. Try again."
            return
        }
        do {
            let bot = try await store.startChat(agent: agent)
            notes[card.card] = nil
            accounts.selection = BotReference(accountId: accounts.accountId, computerId: computerId, botId: bot.id)
            await chats.markOpened(card.card, in: contactId)
        } catch {
            // The host's own words: a stopped share or a removed person says so there.
            notes[card.card] = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
        }
    }
}
