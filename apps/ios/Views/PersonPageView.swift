import KithKit
import KithUI
import SwiftUI

/// One person: who they signed in as, what they can use (tap a row to change it or stop it), their monthly limits, and
/// Remove. From a chat it is the root of a sheet (Close); `back` set means it was pushed from People. Sharing an agent is a
/// card sent in the chat, so there is nothing to pause or configure here.
struct PersonPageView: View {
    let personId: String
    let people: PeopleStore
    let store: BotStore
    /// Debug demos: made-up memory files per agent, no host.
    var memoryDemo: [String: [String]]?
    /// Set when opened from a chat: that contact, whether or not the host's list names this person.
    var contactId: String?
    /// The previous page's name when this page is pushed ("People"); nil is a sheet root with Close.
    var back: String?
    /// Debug demos: what this person spent per agent, no host.
    var spendDemo: [String: PeopleSpend]?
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
    /// Made with the view, not in `.task`: the page can open before that ends.
    @State private var routines: GuestRoutinesModel

    init(personId: String, people: PeopleStore, store: BotStore, memoryDemo: [String: [String]]? = nil,
         contactId: String? = nil, back: String? = nil, spendDemo: [String: PeopleSpend]? = nil) {
        self.personId = personId
        self.people = people
        self.store = store
        self.memoryDemo = memoryDemo
        self.contactId = contactId
        self.back = back
        self.spendDemo = spendDemo
        _routines = State(initialValue: GuestRoutinesModel(host: LiveGuestRoutinesHost(client: { [weak store] in store?.client })))
    }

    private enum Confirm: Identifiable {
        case undo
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

    private var displayName: String { contact.map { PersonChatNames.display($0, person: person) } ?? person?.name ?? "" }

    /// The person in a button or its confirm, where "A guest" would read as a name: "Remove this person".
    private var mention: String { PersonName.mention(displayName) }

    var body: some View {
        // A sheet root has no stack of its own; the one-share page pushes inside it.
        if back == nil {
            NavigationStack { main }
        } else {
            main
        }
    }

    private var main: some View {
        var inner = InnerPage(displayName, root: back == nil, back: back, thing: true) {
            PersonFace(name: displayName, id: contact?.other.userId ?? person?.accountSeed ?? personId, size: 64, faded: contact?.live == false, sky: person?.sky)
        } context: {
            VStack(alignment: .leading, spacing: 2) {
                if let line = ShareWords.signedIn(email: contact?.other.email) { PageContextLine(line) }
                if let contact, let added = addedLine(contact) { PageContextLine(added) }
                if let typed = person?.typedName { PageContextLine("You typed \(typed)") }
            }
        } content: {
            offlineNote
            if let error = people.error ?? chats?.error { PageErrorLine(error) }
            if removed == nil {
                notifications
                if let person {
                    if !person.agents.isEmpty { canUse(person) }
                    // A person can reach a project through a group alone, with no agent shared one to one.
                    if !person.groupProjects.isEmpty { groupProjects(person) }
                    if !person.agents.isEmpty { limits(person) }
                }
                botsSection
                if let person, people.canSetName { nameRow(person) }
                if person != nil { activityRow }
                removeButton
            }
        }
        if let removed { inner = inner.alert { removed } }
        if let contact, contact.live, removed == nil {
            inner = inner.actions {
                PagePillPair(primary: .init("Message", systemImage: "bubble.left") { openChat(contact) },
                             secondary: .init("Share an agent", systemImage: "person.badge.plus") { showShare = true })
            }
        }
        return inner
            .background(Palette.background)
            .refreshable { await people.load() }
            // Reload on appear: another device may have changed them.
            .task {
                await people.load()
                await people.checkCanSetName()
                await store.botGuests.refresh()
                #if DEBUG
                if let demo = DemoScreens.guestAccounts { guest = demo; await demo.load(); return }
                #endif
                if let client = store.client { guest = GuestAccountsModel(host: client) }
                await guest.load()
            }
            .navigationDestination(item: $page) { agent in
                if let person {
                    GuestSharePage(personName: displayName, personId: contact?.other.userId ?? person.accountSeed, hostPerson: person.personId, agent: agent, agentName: agentName(agent),
                                   level: ShareLevel(role: person.agents[agent] ?? .guest), added: contact.flatMap(addedLine), computer: store.hostName, model: guest, routines: routines,
                                   backLabel: displayName, setLevel: { setRole($0.role, of: agent) },
                                   stop: { setRole(nil, of: agent); page = nil }, back: { page = nil })
                        .hidesSystemNavigationBar()
                }
            }
            .botSheets($botSheet, viewer: .owner)
            .kithSheet(isPresented: $showActivity) { ActivitySheet(people: people, personId: personId) }
            .kithSheet(isPresented: $showShare) {
                if let chats, let contact {
                    ShareWithPersonSheet(store: chats, contactId: contact.contactId, agents: ShareAgents.choices([store]), host: store.client)
                }
            }
            .kithDialog("Add \(mention) back?", isPresented: bound(.undo),
                        message: "\(PersonName.sentence(displayName)) gets back the same agents, and you can message each other again.") {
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
        "\(PersonName.sentence(displayName)) can't use your agents or message you. Messages already on \(mention)'s devices stay there. You can undo this."
    }

    @ViewBuilder private var offlineNote: some View {
        if store.isOffline {
            PageEmptyLine("\(store.hostName) is offline. What \(mention) can use changes when it's back.")
        }
    }

    /// The alert of a removed person: through the cloud (Undo, while the cloud says it still may), or through the Mac
    /// (no cloud chat to undo it from: Add back is the way out). Nil while they are active.
    private var removed: PageAlert? {
        let detail = "\(PersonName.sentence(displayName)) can't use your agents or message you."
        if let contact, !contact.live {
            let day = contact.endedAt.map { PersonChatTime.dayLabel(for: $0) } ?? ""
            // Only the one who removed can undo, and only while the cloud says it still may.
            if contact.endedBy == .system {
                return PageAlert(systemImage: "person.crop.circle.badge.minus", title: PersonChatNames.deleted, detail: PersonChatNames.deletedLine, action: nil)
            }
            return PageAlert(systemImage: "person.crop.circle.badge.minus", title: day.isEmpty ? "Removed" : "Removed on \(day)", detail: detail,
                             action: contact.mayUndo == true && !working ? PageAlert.Action("Undo") { confirm = .undo } : nil)
        }
        if let person, person.revoked {
            return PageAlert(systemImage: "person.crop.circle.badge.minus", title: "Removed", detail: detail,
                             action: disabled ? nil : PageAlert.Action("Add \(mention) back") { run { await people.restore(person.personId) } })
        }
        return nil
    }

    /// The bots this person invited, each opening its sheet where the owner can end it.
    @ViewBuilder private var botsSection: some View {
        let bots = store.botGuests.bots(of: personId).filter { !$0.state.isEnded }
        if !bots.isEmpty {
            PageSection("\(PersonName.sentence(displayName))'s bots") {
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

    /// Opens the chat, or goes back to it when this page was opened from there.
    private func openChat(_ contact: Contact) {
        let ref = PersonChatRoute.ref(contact.contactId)
        if accounts.selection != ref { accounts.selection = ref }
        dismissModal()
    }

    private func nameRow(_ person: HostPerson) -> some View {
        PersonNameRow(name: person.name, typed: person.typedName, disabled: disabled) { name in
            run {
                await people.setName(person.personId, name)
                await store.refreshNames()
            }
        }
    }

    /// What they can use, one row each: tap for Can ask, Can work, their accounts or Stop sharing.
    private func canUse(_ person: HostPerson) -> some View {
        PageSection("Can use") {
            PageGrid {
                ForEach(person.agents.keys.sorted(), id: \.self) { agent in
                    let role = person.agents[agent] ?? .guest
                    // "Can work · Ben's accounts" while the switch is on.
                    let line = guest.isOn(agent: agent, person: person.personId)
                        ? "\(ShareLevel(role: role).title) · \(OwnAccountWords.possessive(mention)) accounts" : ShareLevel(role: role).title
                    PageRow(title: agentName(agent), subtitle: line, trailing: .chevron, open: { page = agent }) {
                        PersonChatAgentFace(agent: agent, name: agentName(agent), size: 46,
                                            source: store.bots.values.first { $0.hqAgent == agent }?.avatarSource)
                    }
                    .disabled(disabled)
                }
            }
        }
    }

    /// Projects reached through a group room: read-only, never part of the individual list `setRole` writes back.
    private func groupProjects(_ person: HostPerson) -> some View {
        PageSection("Projects") {
            PageGrid {
                ForEach(person.groupProjectRows) { item in
                    PageRow(title: item.project, subtitle: "via \(item.rooms.joined(separator: ", "))", trailing: .none) {
                        TileIcon(systemName: "arrow.triangle.branch")
                    }
                }
            }
        }
    }

    /// One monthly limit per shared agent: the owner's only spend control.
    private func limits(_ person: HostPerson) -> some View {
        PageSection("Monthly limit") {
            PageGrid {
                ForEach(person.agents.keys.sorted(), id: \.self) { agent in
                    PersonLimitRow(store: store, agent: agent, name: agentName(agent), person: person, demo: spendDemo?[agent],
                                   source: store.bots.values.first { $0.hqAgent == agent }?.avatarSource)
                }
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
        PageSection("Activity") {
            PageGrid {
                PageRow(title: "What \(mention) asked", subtitle: "Last 90 days", trailing: .chevron, open: { showActivity = true }) {
                    TileIcon(systemName: "list.bullet.rectangle")
                }
            }
        }
    }

    /// The chat's notifications, per person; not shown for a person with no live chat (no contact, or removed).
    @ViewBuilder private var notifications: some View {
        if let chats, let contact, contact.live {
            PageGrid {
                SettingToggleRow("Notifications", subtitle: "New messages in the chat with \(mention)", icon: "bell",
                                 isOn: Binding(get: { contact.muted != true }, set: { on in Task { await chats.setMuted(contact.contactId, !on) } }))
            }
        }
    }

    private var removeButton: some View {
        // A removal through the cloud doesn't need the Mac; the old host path does.
        let blocked = contact == nil ? disabled : working
        return PageEndButton("Remove \(mention)", role: .destructive,
                             confirm: (title: "Remove \(mention)?", message: removeMessage, action: "Remove")) {
            run { await remove() }
        }
        .disabled(blocked)
    }
}

/// One agent's monthly limit for this person: a meter, and a menu to change it.
private struct PersonLimitRow: View {
    let person: HostPerson
    let name: String
    let source: String?
    @State private var spend: PeopleSpend
    @State private var asking = false
    @State private var custom = ""

    init(store: BotStore, agent: String, name: String, person: HostPerson, demo: PeopleSpend? = nil, source: String? = nil) {
        self.person = person
        self.name = name
        self.source = source
        self.agent = agent
        _spend = State(initialValue: demo ?? PeopleSpend(store: store, agent: agent))
    }

    private let agent: String

    private var face: some View { PersonChatAgentFace(agent: agent, name: name, size: 46, source: source) }

    var body: some View {
        Group {
            if let people = spend.people {
                let s = people.spend(of: person.personId)
                Menu {
                    ForEach(Spend.budgetPresets, id: \.self) { amount in
                        Button(Spend.money(amount)) { set(amount) }
                    }
                    Button("No limit") { set(nil) }
                    Button("Custom…") { custom = s.budget.map { String(format: "%g", $0) } ?? ""; asking = true }
                } label: {
                    if let budget = s.budget {
                        PageMeterRow(title: name, value: people.line(for: person.personId), fraction: Spend.fullness(s.spent, budget)) { face }
                    } else {
                        PageRow(title: name, subtitle: "No limit · \(people.line(for: person.personId))") { face }
                    }
                }
                .buttonStyle(.plain)
                .disabled(spend.busy != nil)
                .accessibilityHint("Change the monthly limit")
                .alert("Monthly limit for \(name)", isPresented: $asking) {
                    TextField("25", text: $custom).keyboardType(.decimalPad)
                    Button("Set") { if let amount = typed { set(amount) } }
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text("Dollars a month.")
                }
            } else {
                // Not loaded yet, or the host can't say: the row stays, and says nothing it doesn't know.
                PageRow(title: name, subtitle: "") { face }
            }
        }
        .task { await spend.load() }
    }

    private var typed: Double? { Double(custom.trimmingCharacters(in: .whitespaces)).flatMap { $0 > 0 ? $0 : nil } }

    private func set(_ budget: Double?) { Task { await spend.setBudget(person.personId, budget) } }
}
