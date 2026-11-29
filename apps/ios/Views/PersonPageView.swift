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
        Group {
            if let contact, !contact.live {
                CardForm {
                    header(name: displayName, state: "Removed", danger: false, contact: contact)
                    removedNote
                    removedCard(contact)
                }
            } else if let person {
                CardForm {
                    header(name: person.name, state: PersonState(person) == .paused ? "Paused" : PersonState(person) == .invited ? "Invited, not joined" : "Active",
                           danger: PersonState(person) == .paused, contact: contact)
                    offlineNote
                    if let error = people.error ?? chats?.error {
                        Text(error).font(.footnote).foregroundStyle(Palette.danger)
                    }
                    switch PersonState(person) {
                    case .invited:
                        invited
                        removeSection(person)
                    case .paused:
                        paused(person)
                        memory(person)
                    case .active:
                        agentsSection(person)
                        memory(person)
                        PersonRoomsSection(person: person, people: people, disabled: disabled)
                        PersonBotsSection(person: person, people: people, store: store)
                        pauseSection(person)
                        removeSection(person)
                    }
                }
            } else if let contact {
                // The host's list can't say who this is (the Mac is asleep, or the list is older): the contact is enough
                // to message them and to remove them.
                CardForm {
                    header(name: displayName, state: contact.paused == true ? "Paused" : "Active", danger: contact.paused == true, contact: contact)
                    offlineNote
                    if let error = chats?.error { Text(error).font(.footnote).foregroundStyle(Palette.danger) }
                    removeSection(name: displayName, contact: contact)
                }
            } else {
                Color.clear
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader(displayName) }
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
                    message: "\(displayName) gets back the agents and rooms they had, and you can message each other again.") {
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
        guard contact != nil else { return "Removes their access. You can undo this. " + (effect(of: person) ?? "") }
        let lead = "\(displayName) can't use your agents or message you. Messages already on \(displayName)'s devices stay there. You can undo this."
        return [lead, person.flatMap { RoomPeopleLogic.revokeLine(person: $0.name, rooms: store.rooms(of: $0.personId).map(\.name)) }]
            .compactMap { $0 }.joined(separator: " ")
    }

    private var offlineNote: some View {
        Group {
            if store.isOffline {
                Text("\(store.hostName) is offline. \(displayName)'s agents and rooms can change when it's back.")
                    .font(.footnote).foregroundStyle(Palette.secondary)
            }
        }
    }

    private var removedNote: some View {
        Group {
            if let error = chats?.error { Text(error).font(.footnote).foregroundStyle(Palette.danger) }
        }
    }

    private func removedCard(_ contact: Contact) -> some View {
        let day = contact.endedAt.map { PersonChatTime.dayLabel(for: $0) } ?? ""
        return CardSection {
            HStack {
                Text(day.isEmpty ? "Removed" : "Removed on \(day)").foregroundStyle(Palette.text)
                Spacer()
                Button("Undo") { confirm = .undo }
                    .fontWeight(.semibold).foregroundStyle(Palette.accent)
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
        return ["They lose access to this computer, with their bots and room seats. Their chats and memory stay.",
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
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Image(systemName: "person.crop.circle.fill").font(.system(size: 40)).foregroundStyle(Palette.secondary)
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).font(.title3.weight(.semibold))
                    Text(state).font(.subheadline).foregroundStyle(danger ? Palette.danger : Palette.secondary)
                }
                Spacer()
            }
            .accessibilityElement(children: .combine)
            if let contact {
                Button { openChat(contact) } label: {
                    Label("Message", systemImage: "bubble.left").font(.subheadline.weight(.semibold))
                        .foregroundStyle(Palette.background)
                        .padding(.horizontal, 18).padding(.vertical, 9)
                        .background(Palette.ink, in: Capsule())
                }
                .buttonStyle(.plain)
            }
        }
    }

    /// Opens the chat, or goes back to it when this page was opened from there.
    private func openChat(_ contact: Contact) {
        let ref = PersonChatRoute.ref(contact.contactId)
        if accounts.selection != ref { accounts.selection = ref }
        dismissModal()
    }

    private var invited: some View {
        CardSection(footer: "They have not accepted yet. Cancel their link from Sharing if you changed your mind.") {
            Text("Invited, not joined").foregroundStyle(Palette.text)
        }
    }

    private func agentsSection(_ person: HostPerson) -> some View {
        let held = person.agents.keys.sorted()
        return CardSection("Agents", footer: held.isEmpty ? "No agents yet. Share one from the Sharing screen." : nil) {
            ForEach(held, id: \.self) { agent in
                PersonAgentCard(person: person, agent: agent, people: people, store: store, disabled: disabled)
            }
        }
    }

    /// What each agent keeps about them: still there, and still forgettable, while they are paused.
    private func memory(_ person: HostPerson) -> some View {
        PersonMemorySection(personName: person.name, personId: person.personId, agents: person.agents.keys.sorted(),
                            store: store, demo: memoryDemo)
    }

    private func pauseSection(_ person: HostPerson) -> some View {
        CardSection(footer: "Pause stops their access, their bots and room seats. Resume brings it back.") {
            Button { confirm = .pause } label: {
                Label("Pause \(person.name)", systemImage: "pause.circle")
                    .foregroundStyle(Palette.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(disabled)
        }
    }

    private func paused(_ person: HostPerson) -> some View {
        CardSection(footer: "\(person.name) can't use this computer, and neither can their bots. Their chats and memory stay.") {
            Button { run { await people.restore(personId) } } label: {
                Label("Resume \(person.name)", systemImage: "play.circle")
                    .foregroundStyle(Palette.accent)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(disabled)
        }
    }

    private func removeSection(_ person: HostPerson) -> some View {
        removeSection(name: person.name, contact: contact)
    }

    private func removeSection(name: String, contact: Contact?) -> some View {
        // A removal through the cloud doesn't need the Mac; the old host path does.
        let blocked = contact == nil ? disabled : working
        return CardSection(footer: contact == nil ? "Removes their access. You can undo this."
                           : "\(name) loses your agents and can't message you. You can undo this.") {
            Button { confirm = .remove } label: {
                Label("Remove \(name)", systemImage: "person.badge.minus")
                    .foregroundStyle(Palette.danger)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(blocked)
        }
    }
}

/// One agent the person holds: its level, and their monthly limit on it.
private struct PersonAgentCard: View {
    let person: HostPerson
    let agent: String
    let people: PeopleStore
    let disabled: Bool
    @State private var spend: PeopleSpend

    init(person: HostPerson, agent: String, people: PeopleStore, store: BotStore, disabled: Bool) {
        self.person = person
        self.agent = agent
        self.people = people
        self.disabled = disabled
        _spend = State(initialValue: PeopleSpend(store: store, agent: agent))
    }

    private var role: InviteRole { person.agents[agent] ?? .guest }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(agent).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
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
