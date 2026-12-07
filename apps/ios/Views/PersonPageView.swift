import KithKit
import KithUI
import SwiftUI

/// One person: each agent they hold with its level and monthly limit, and Pause (a suspend the owner can undo).
/// Opened from the Sharing screen and the People screen. Chat with the person is a later phase.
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

    private enum Confirm: Identifiable {
        case pause, remove, undo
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
        PageScroll {
            if let contact, !contact.live {
                header(name: displayName, state: "Removed", danger: false, contact: contact)
                if let error = chats?.error { PageErrorLine(error) }
                removedCard(contact)
            } else if let person {
                let state = PersonState(person)
                header(name: person.name, state: state == .paused ? "Paused" : state == .invited ? "Invited, not joined" : "Active",
                       danger: state == .paused, contact: contact)
                offlineNote
                if let error = people.error ?? chats?.error { PageErrorLine(error) }
                switch state {
                case .invited:
                    invited
                    endSection(person)
                case .paused, .active:
                    agentsSection(person)
                    if state == .active {
                        accessSection(person)
                        PersonRoomsSection(person: person, people: people, disabled: disabled)
                        PersonBotsSection(person: person, people: people, store: store)
                    }
                    endSection(person)
                }
            } else if let contact {
                // The host's list can't say who this is (the Mac is asleep, or the list is older): the contact is enough
                // to message them and to remove them.
                header(name: displayName, state: contact.paused == true ? "Paused" : "Active", danger: contact.paused == true, contact: contact)
                offlineNote
                if let error = chats?.error { PageErrorLine(error) }
                endSection(name: displayName, person: nil, contact: contact)
            }
        }
        .background(Palette.background)
        // The big header carries the name; the bar is only the way out.
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("") }
        .refreshable { await people.load() }
        // Reload on appear: another device may have changed them.
        .task { await people.load(); await people.loadProjects(); await store.refreshAllRoomPeople() }
        .kithDialog("Pause \(person?.name ?? "")?", isPresented: bound(.pause), message: effect(of: person)) {
            [DialogAction("Pause", destructive: true) { run { await people.remove(personId) } }]
        }
        .kithDialog("Remove \(displayName)?", isPresented: bound(.remove),
                    message: removeMessage) {
            [DialogAction("Remove", destructive: true) { run { await remove() } }]
        }
        .kithDialog("Add \(displayName) back?", isPresented: bound(.undo),
                    message: "\(displayName) gets back the agents and rooms from before, and you can message each other again.") {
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
        guard contact != nil else { return "Removes access. You can undo this. " + (effect(of: person) ?? "") }
        let lead = "\(displayName) can't use your agents or message you. Messages already on \(displayName)'s devices stay there. You can undo this."
        return [lead, person.flatMap { RoomPeopleLogic.revokeLine(person: $0.name, rooms: store.rooms(of: $0.personId).map(\.name)) }]
            .compactMap { $0 }.joined(separator: " ")
    }

    @ViewBuilder private var offlineNote: some View {
        if store.isOffline {
            PageEmptyLine("\(store.hostName) is offline. \(displayName)'s agents and rooms can change when it's back.")
        }
    }

    private func removedCard(_ contact: Contact) -> some View {
        let day = contact.endedAt.map { PersonChatTime.dayLabel(for: $0) } ?? ""
        return CardSection {
            HStack {
                Text(day.isEmpty ? "Removed" : "Removed on \(day)").foregroundStyle(Palette.text)
                Spacer()
                Button("Add back") { confirm = .undo }
                    .fontWeight(.semibold).foregroundStyle(Palette.text)
                    .disabled(working)
            }
        }
    }

    private func bound(_ kind: Confirm) -> Binding<Bool> {
        Binding(get: { confirm == kind }, set: { if !$0, confirm == kind { confirm = nil } })
    }

    /// Pausing also cuts off their bots and room seats; the confirm says so.
    private func effect(of person: HostPerson?) -> String? {
        guard let person else { return nil }
        return ["Ends \(person.name)'s access to this computer, with \(person.name)'s bots and room seats. Chats and memory stay.",
                RoomPeopleLogic.revokeLine(person: person.name, rooms: store.rooms(of: person.personId).map(\.name))]
            .compactMap { $0 }.joined(separator: " ")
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

    private func header(name: String, state: String, danger: Bool, contact: Contact?) -> some View {
        IdentityHeader(name: name) {
            PersonFace(name: name, id: contact?.contactId ?? personId, size: 56, faded: contact?.live == false)
        } context: {
            // Danger colour only ever sits on its word.
            Text(state).font(.subheadline).foregroundStyle(danger ? Palette.danger : Palette.secondary).lineLimit(1)
        } actions: {
            if let contact, contact.live { PagePill(title: "Message", systemImage: "bubble.left") { openChat(contact) } }
        }
    }

    /// Opens the chat, or goes back to it when this page was opened from there.
    private func openChat(_ contact: Contact) {
        let ref = PersonChatRoute.ref(contact.contactId)
        if accounts.selection != ref { accounts.selection = ref }
        dismissModal()
    }

    private var invited: some View {
        PageFooter("Not accepted yet. Cancel the link from Sharing if you changed your mind.")
    }

    /// Who they hold, with what each agent remembers about them; a row opens those notes.
    private func agentsSection(_ person: HostPerson) -> some View {
        let held = person.agents.keys.sorted()
        return PageSection("Agents") {
            if held.isEmpty {
                PageEmptyLine("No agents yet. Share one from the Sharing screen.")
            } else {
                PersonAgentRows(personName: person.name, personId: person.personId,
                                agents: held.map { ($0, person.agents[$0] ?? .guest) }, store: store, demo: memoryDemo)
            }
        }
    }

    /// Each agent's level and monthly limit, in the settings look: these are controls, not things to browse.
    @ViewBuilder private func accessSection(_ person: HostPerson) -> some View {
        let held = person.agents.keys.sorted()
        if !held.isEmpty {
            CardSection("Access") {
                ForEach(held, id: \.self) { agent in
                    PersonAgentCard(person: person, agent: agent, people: people, store: store, disabled: disabled)
                }
            }
        }
    }

    private func endSection(_ person: HostPerson) -> some View {
        endSection(name: person.name, person: person, contact: contact)
    }

    /// Pause (or Resume) and Remove together at the end, with one footer.
    private func endSection(name: String, person: HostPerson?, contact: Contact?) -> some View {
        // A removal through the cloud doesn't need the Mac; the old host path does.
        let blocked = contact == nil ? disabled : working
        let paused = person.map { PersonState($0) == .paused } ?? false
        let canPause = person.map { PersonState($0) == .active } ?? false
        let footer = paused ? "\(name) and \(name)'s bots can't use this computer. Chats and memory stay. Remove ends access; you can undo it."
            : canPause ? "Pause stops \(name)'s access, bots and room seats; Resume brings them back. Remove ends it; you can undo that." // pronoun-ok: about access, bots and seats
            : contact == nil ? "Removes access. You can undo this."
            : "\(name) loses your agents and can't message you. You can undo this."
        return CardSection(footer: footer) {
            if paused {
                row("Resume \(name)", icon: "play.circle", color: Palette.text, off: disabled) { run { await people.restore(personId) } }
            } else if canPause {
                row("Pause \(name)", icon: "pause.circle", color: Palette.text, off: disabled) { confirm = .pause }
            }
            row("Remove \(name)", icon: "person.badge.minus", color: Palette.danger, off: blocked) { confirm = .remove }
        }
    }

    private func row(_ title: String, icon: String, color: Color, off: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: icon)
                .foregroundStyle(color)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(off)
    }
}

/// One agent the person holds: its level, and their monthly limit on it.
private struct PersonAgentCard: View {
    let person: HostPerson
    let agent: String
    let people: PeopleStore
    let store: BotStore
    let disabled: Bool
    @State private var spend: PeopleSpend

    init(person: HostPerson, agent: String, people: PeopleStore, store: BotStore, disabled: Bool) {
        self.person = person
        self.agent = agent
        self.people = people
        self.store = store
        self.disabled = disabled
        _spend = State(initialValue: PeopleSpend(store: store, agent: agent))
    }

    private var role: InviteRole { person.agents[agent] ?? .guest }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(store.bots.values.first { $0.hqAgent == agent }?.name ?? agent).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            SegmentedChoice(selection: Binding(get: { role }, set: { set($0) }),
                            options: [InviteRole.guest, .member].map { ($0, $0.levelTitle) })
                .disabled(disabled)
            Text(role.levelMeaning).font(.footnote).foregroundStyle(Palette.secondary)
            PersonAgentLimit(spend: spend, personId: person.personId, name: person.name)
        }
        .task { await spend.load() }
    }

    private func set(_ new: InviteRole) {
        guard new != role else { return }
        var agents = person.agents
        agents[agent] = new
        Task { _ = await people.setAccess(person.personId, agents: agents, projects: person.projects) }
    }
}
