import KithKit
import KithUI
import SwiftUI

extension View {
    /// Hands the account's person chats to everything below, when it has any.
    @ViewBuilder func personChats(_ store: PersonChatStore?) -> some View {
        if let store { environment(store) } else { self }
    }
}

/// A person chat pushed over Crew. The header opens the person page for the one who invited, the contact sheet for the
/// invited person.
struct PersonChatScreen: View {
    let contactId: String
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?
    @Environment(AccountStore.self) private var accounts
    @State private var showPage = false
    @State private var crewPeople = CrewPeople()

    var body: some View {
        if let chats, let contact = chats.contact(contactId) {
            PersonChatView(store: chats, contactId: contactId, subline: subline(contact), agentAccess: agentAccess(contact),
                           openPage: { showPage = true }, back: { accounts.selection = nil })
                .kithSheet(isPresented: $showPage) { page(contact) }
                .task(id: contact.role) {
                    guard contact.role == .inviter else { return }
                    await crewPeople.load(ownedStores)
                    await bindComputer(chats)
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
            guard let ids = try? await store.client?.personChatContactIds(), ids.contains(contactId) else { continue }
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
        guard contact.role == .inviter else { return nil }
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
        guard contact.role == .inviter else { return nil }
        guard let person = listed(contact)?.person else { return nil }
        let names = person.agents.keys.sorted()
        if names.isEmpty { return "Person" }
        let shown = names.prefix(2).joined(separator: ", ")
        return "Uses " + shown + (names.count > 2 ? " +\(names.count - 2)" : "")
    }

    @ViewBuilder private func page(_ contact: Contact) -> some View {
        if contact.role == .inviter, let found = listed(contact) {
            PersonPageView(personId: found.person.personId, people: found.service.store, store: found.store, contactId: contact.contactId)
        } else if contact.role == .inviter, let store = ownedStores.first {
            // The Mac's list can't name them: the page draws from the contact.
            PersonPageView(personId: "", people: PeopleStore(store: store), store: store, contactId: contact.contactId)
        } else {
            ContactSheet(contact: contact)
        }
    }
}

/// The invited person's view of the one who invited them: who, and which devices their messages are sealed to.
private struct ContactSheet: View {
    let contact: Contact

    private var devices: [(label: String, added: String)] {
        let theirs = contact.directory?.devices.filter { $0.userId == contact.other.userId } ?? []
        let computers = contact.directory?.computers.filter { $0.userId == contact.other.userId } ?? []
        return theirs.sorted { $0.addedAt < $1.addedAt }.map { (PersonChatNames.platform($0.platform), "Added \(PersonChatTime.dayLabel(for: $0.addedAt))") }
            + computers.map { _ in ("Computer", "") }
    }

    var body: some View {
        let name = PersonChatNames.display(contact)
        CardForm {
            HStack(spacing: 12) {
                PersonFace(name: name, id: contact.contactId, size: 44)
                Text(name).font(.title3.weight(.semibold))
                Spacer()
            }
            if !devices.isEmpty {
                CardSection("\(name)'s devices", footer: "Messages are encrypted to each of these. If you don't recognise one, ask \(name).") {
                    ForEach(Array(devices.enumerated()), id: \.offset) { _, device in
                        HStack {
                            Text(device.label).foregroundStyle(Palette.text)
                            Spacer()
                            Text(device.added).foregroundStyle(Palette.secondary)
                        }
                    }
                }
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader(name) }
    }
}
