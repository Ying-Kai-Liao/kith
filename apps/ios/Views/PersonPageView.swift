import KithKit
import KithUI
import SwiftUI

/// One person: who they signed in as, what they can use (tap a row to change it or stop it), and Remove. Opened from their
/// chat. Sharing an agent is a card sent in the chat, so there is nothing to pause or configure here.
struct PersonPageView: View {
    let personId: String
    let people: PeopleStore
    let store: BotStore
    /// Debug demos: made-up memory files per agent, no host.
    var memoryDemo: [String: [String]]?
    /// Set when opened from a chat: that contact, whether or not the host's list names this person.
    var contactId: String?
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismissModal) private var dismissModal
    @State private var confirm: Confirm?
    @State private var working = false
    @State private var showShare = false
    @State private var showActivity = false
    @State private var botSheet: BotSheetTarget?
    /// The agent whose one-share page is open (Can do, the accounts switch, Stop sharing).
    @State private var page: String?
    @State private var guest = GuestAccountsModel(host: NoGuestAccountsHost())

    private enum Confirm: Identifiable {
        case remove, undo
        var id: Self { self }
    }

    private var person: HostPerson? { people.person(personId) }
    private var disabled: Bool { people.busy || working || store.isOffline }

    /// This person's chat, when the cloud knows them as a contact. Hidden until it has answered and this device has a box key.
    private var contact: Contact? {
        guard let chats, chats.ready else { return nil }
        if let contactId { return chats.contact(contactId) }
        return person.flatMap { PersonChatMatch.contact(for: $0, in: chats.contacts) }
    }

    private var displayName: String { person?.name ?? contact.map(PersonChatNames.display) ?? "" }

    var body: some View {
        if let agent = page, let person {
            GuestSharePage(personName: displayName, personId: contact?.contactId ?? personId, hostPerson: person.personId, agent: agent, agentName: agentName(agent),
                           level: ShareLevel(role: person.agents[agent] ?? .guest), added: contact.flatMap(addedLine), computer: store.hostName, model: guest,
                           backLabel: displayName, setLevel: { setRole($0.role, of: agent) },
                           stop: { setRole(nil, of: agent); page = nil }, back: { page = nil })
        } else {
            main
        }
    }

    private var main: some View {
        PageScroll {
            header(contact: contact)
            offlineNote
            if let error = people.error ?? chats?.error { PageErrorLine(error) }
            if let contact, !contact.live {
                removedCard(contact)
            } else if let person, person.revoked {
                // Removed through the Mac (no cloud chat to undo it from): Add back is the way out.
                hostRemovedCard(person)
            } else {
                if let person, !person.agents.isEmpty {
                    canUse(person)
                    limits(person)
                }
                botsSection
                if person != nil { activityRow }
                removeSection
            }
        }
        .background(Palette.background)
        // The big header carries the name; the bar is only the way out.
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("") }
        .refreshable { await people.load() }
        // Reload on appear: another device may have changed them.
        .task {
            await people.load()
            await store.botGuests.refresh()
            #if DEBUG
            if let demo = DemoScreens.guestAccounts { guest = demo; await demo.load(); return }
            #endif
            if let client = store.client { guest = GuestAccountsModel(host: client) }
            await guest.load()
        }
        .botSheets($botSheet, viewer: .owner)
        .kithSheet(isPresented: $showActivity) { ActivitySheet(people: people, personId: personId) }
        .kithSheet(isPresented: $showShare) {
            if let chats, let contact {
                ShareWithPersonSheet(store: chats, contactId: contact.contactId, agents: ShareAgents.choices([store]), host: store.client)
            }
        }
        .kithDialog("Remove \(displayName)?", isPresented: bound(.remove), message: removeMessage) {
            [DialogAction("Remove", destructive: true) { run { await remove() } }]
        }
        .kithDialog("Add \(displayName) back?", isPresented: bound(.undo),
                    message: "\(displayName) gets back the same agents, and you can message each other again.") {
            [DialogAction("Add Back") { run { if let contact { _ = await chats?.undo(contact.contactId) }; await people.load() } }]
        }
    }

    /// With a contact the removal goes to the cloud (it works while the Mac sleeps); the Mac hears of it from there.
    private func remove() async {
        guard let contact, let chats else { _ = await people.remove(personId); return }
        _ = await chats.remove(contact.contactId)
        await people.load()
    }

    private var removeMessage: String {
        "\(displayName) can't use your agents or message you. Messages already on \(displayName)'s devices stay there. You can undo this."
    }

    @ViewBuilder private var offlineNote: some View {
        if store.isOffline {
            PageEmptyLine("\(store.hostName) is offline. \(displayName)'s agents can change when it's back.")
        }
    }

    private func removedCard(_ contact: Contact) -> some View {
        let day = contact.endedAt.map { PersonChatTime.dayLabel(for: $0) } ?? ""
        return CardSection {
            HStack {
                Text(day.isEmpty ? "Removed" : "Removed on \(day)").foregroundStyle(Palette.text)
                Spacer()
                // Only the one who removed can undo, and only while the cloud says it still may.
                if contact.mayUndo == true {
                    Button("Undo") { confirm = .undo }
                        .fontWeight(.semibold).foregroundStyle(Palette.text)
                        .disabled(working)
                }
            }
        }
    }

    private func hostRemovedCard(_ person: HostPerson) -> some View {
        CardSection {
            HStack {
                Text("Removed").foregroundStyle(Palette.text)
                Spacer()
                Button("Add \(displayName) back") { run { await people.restore(person.personId) } }
                    .fontWeight(.semibold).foregroundStyle(Palette.text)
                    .disabled(disabled)
            }
        }
    }

    /// The bots this person invited, each opening its sheet where the owner can end it.
    @ViewBuilder private var botsSection: some View {
        let bots = store.botGuests.bots(of: personId).filter { !$0.state.isEnded }
        if !bots.isEmpty {
            PageSection("\(displayName)'s bots") {
                ForEach(bots) { bot in
                    BotGuestRow(bot: bot, viewer: .owner, store: store,
                                open: { botSheet = BotSheetTarget(store: store, kind: .detail($0)) },
                                newLink: { bot in Task { if let next = await BotSheetTarget.newLink(for: bot, on: store) { botSheet = next } } })
                }
            }
        }
    }

    private func bound(_ kind: Confirm) -> Binding<Bool> {
        Binding(get: { confirm == kind }, set: { if !$0, confirm == kind { confirm = nil } })
    }

    /// A tap runs once: the buttons wait while it is in flight.
    private func run(_ work: @escaping () async -> Void) {
        guard !working else { return }
        working = true
        Task {
            await work()
            working = false
        }
    }

    private func agentName(_ agent: String) -> String { store.bots.values.first { $0.hqAgent == agent }?.name ?? agent }

    /// "Added 6 Dec", "Added today".
    private func addedLine(_ contact: Contact) -> String? {
        chats?.addedAt(contact.contactId).map { OwnAccountWords.added(atMs: $0, locale: PersonChatTime.appLocale) }
    }

    private func header(contact: Contact?) -> some View {
        IdentityHeader(name: displayName) {
            PersonFace(name: displayName, id: contact?.contactId ?? personId, size: 56, faded: contact?.live == false)
        } context: {
            if let line = ShareWords.signedIn(email: contact?.other.email) {
                Text(line).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(2)
            }
            if let contact, let added = addedLine(contact) {
                Text(added).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
            }
        } actions: {
            if let contact, contact.live {
                HStack(spacing: 8) {
                    PagePill(title: "Message", systemImage: "bubble.left") { openChat(contact) }
                    PagePill(title: "Share an agent", systemImage: "person.badge.plus") { showShare = true }
                }
            }
        }
    }

    /// Opens the chat, or goes back to it when this page was opened from there.
    private func openChat(_ contact: Contact) {
        let ref = PersonChatRoute.ref(contact.contactId)
        if accounts.selection != ref { accounts.selection = ref }
        dismissModal()
    }

    /// What they can use, one row each: tap for Can ask, Can work or Stop sharing.
    private func canUse(_ person: HostPerson) -> some View {
        PageSection("Can use") {
            ForEach(person.agents.keys.sorted(), id: \.self) { agent in
                let role = person.agents[agent] ?? .guest
                Button { page = agent } label: {
                    HStack(spacing: 12) {
                        PersonChatAgentFace(agent: agent, name: agentName(agent), size: 30,
                                            source: store.bots.values.first { $0.hqAgent == agent }?.avatarSource)
                        Text(agentName(agent)).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
                        Spacer()
                        // "Can work · Ben's accounts" while the switch is on.
                        Text(guest.isOn(agent: agent, person: person.personId) ? "\(ShareLevel(role: role).title) · \(OwnAccountWords.possessive(displayName)) accounts" : ShareLevel(role: role).title)
                            .font(.subheadline).foregroundStyle(Palette.secondary)
                        Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(Palette.tertiary)
                    }
                    .frame(minHeight: 50).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(disabled)
            }
        }
    }

    /// One monthly limit per shared agent: the owner's only spend control.
    private func limits(_ person: HostPerson) -> some View {
        PageSection("Monthly limit") {
            ForEach(person.agents.keys.sorted(), id: \.self) { agent in
                PersonLimitRow(store: store, agent: agent, name: agentName(agent), person: person)
            }
        }
    }

    /// Today's `setPersonAccess`: nil stops sharing the agent.
    private func setRole(_ role: InviteRole?, of agent: String) {
        guard let person else { return }
        var agents = person.agents
        agents[agent] = role
        Task { _ = await people.setAccess(person.personId, agents: agents, projects: person.projects) }
    }

    /// What this person asked the computer to do, kept 90 days.
    private var activityRow: some View {
        CardSection {
            Button { showActivity = true } label: {
                LinkRow { Label("Activity", systemImage: "list.bullet.rectangle") }
            }
            .buttonStyle(.plain)
        }
    }

    private var removeSection: some View {
        // A removal through the cloud doesn't need the Mac; the old host path does.
        let blocked = contact == nil ? disabled : working
        return Button { confirm = .remove } label: {
            Text("Remove \(displayName)").font(.body.weight(.semibold)).foregroundStyle(Palette.danger)
                .frame(maxWidth: .infinity, minHeight: 48)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(blocked)
    }
}

/// One agent's monthly limit for this person, in the settings look.
private struct PersonLimitRow: View {
    let person: HostPerson
    @State private var spend: PeopleSpend
    let name: String

    init(store: BotStore, agent: String, name: String, person: HostPerson) {
        self.person = person
        self.name = name
        _spend = State(initialValue: PeopleSpend(store: store, agent: agent))
    }

    var body: some View {
        Group {
            if spend.people != nil {
                PersonAgentLimit(spend: spend, personId: person.personId, name: name)
            } else {
                // Spend didn't load (no host, or an older one): the row is still there, as No limit.
                HStack {
                    Text(name).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
                    Spacer()
                    Text("No limit").font(.subheadline).foregroundStyle(Palette.secondary)
                    Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(Palette.tertiary)
                }
                .frame(minHeight: 50)
            }
        }
        .task { await spend.load() }
    }
}
