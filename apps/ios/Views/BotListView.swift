import KithKit
import KithUI
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// Crew, the home screen: every room on every computer as one list under the morning sky, a top bar (your picture,
/// the Crew switch, new chat) and the dock at the bottom, where typing filters the list in place.
/// A `List` with its styling taken away, for the system's reordering: touch and hold opens a room's menu, and
/// dragging it (before or after the menu shows) moves it, where the order setting allows.
struct BotListView: View {
    @Binding var tab: HomeTab
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    /// Person chats; nil until the account has a cloud, a box key and an answer from `listContacts`.
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?
    @Environment(\.scenePhase) private var scenePhase
    /// Inviter chats this person unpinned, and those they pinned (contact ids, comma separated).
    @AppStorage("crew.unpinnedChats") private var unpinnedChats = ""
    @AppStorage("crew.pinnedChats") private var pinnedChats = ""
    @State private var editing: EditTarget?
    @State private var editingGroup: GroupTarget?
    @State private var confirmDelete: RosterItem?
    @State private var newChat: ChatTarget?
    @State private var botSheet: BotSheetTarget?
    @State private var sharingAgent: ShareAgentTarget?
    fileprivate struct ShareAgentTarget: Identifiable {
        let store: BotStore
        let agent: String
        let name: String
        let id: String
        @MainActor init(store: BotStore, agent: String, name: String) {
            self.store = store
            self.agent = agent
            self.name = name
            id = "\(store.computer.id)/\(agent)"
        }
    }
    fileprivate struct ChatTarget: Identifiable {
        let store: BotStore
        let id: ComputerID
        @MainActor init(store: BotStore) {
            self.store = store
            id = store.computer.id
        }
    }
    /// The room whose row is lifted, to drag or for its menu.
    @State private var lifted: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Computers left out of the list on this device, comma-separated IDs.
    @AppStorage("hiddenComputers") private var hiddenComputers = ""
    @AppStorage(CrewOrderMode.storageKey) private var orderStored = CrewOrderMode.automatic.rawValue

    /// Which rows Crew shows: All, People, Agents or Groups.
    private var filter: CrewFilter {
        get { app.crewFilter }
        nonmutating set { app.crewFilter = newValue }
    }
    /// The people of each computer this account owns, for the person rows.
    @State private var crewPeople = CrewPeople()
    @State private var personTarget: CrewPersonTarget?
    // The dock.
    @State private var query = DemoScreens.query
    @State private var files: [OutgoingFile] = []
    @State private var pickingPhotos = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var pickingFiles = false
    @State private var pickingCamera = false
    @State private var picking: AgentPick?
    /// The agent the person tapped in the "Goes to" pill; it holds until the box is cleared.
    @State private var goesPick: String?
    /// The room list's label filter: one label at a time, applied in place to the crew.
    @State private var labelFilter: String?
    @State private var calling: CallTarget?
    @State private var dictation = HomeDictation()

    // Never re-sort while a finger is on the list.
    @GestureState private var touching = false
    @State private var scrolling = false
    @State private var hold = CrewOrderHold()
    /// Results group under People, Groups, Agents, Topics once the list scrolls (the keyboard drops); typing ranks again.
    @State private var grouped = false
    /// Agents put to sleep from their menu, by row id, until they next work or get a message.
    @State private var sleepers: [String: CrewSleep] = [:]

    struct CallTarget: Identifiable {
        let store: BotStore
        let botId: String
        let id: String
        @MainActor init(store: BotStore, botId: String) {
            self.store = store
            self.botId = botId
            id = "\(store.computer.id)/\(botId)"
        }
    }

    init(tab: Binding<HomeTab>) { _tab = tab }

    private var mode: CrewOrderMode { CrewOrderMode(stored: orderStored) }

    private var shownIDs: Set<ComputerID> {
        Set(ComputerSelection(all: accounts.computers.map(\.id), hidden: hiddenComputers).shown)
    }

    private var shownStores: [BotStore] {
        accounts.computers.filter { shownIDs.contains($0.id) }.compactMap { accounts.store(for: $0.id) }
    }

    /// Computers that can take a new bot right now.
    private var onlineStores: [BotStore] {
        allStores.filter { $0.connection == .online && $0.mismatch == nil }
    }

    /// Computers this account owns: new bots and groups are made there. A computer joined by invite
    /// takes `New chat` instead, since an invited person's chat is made by the computer.
    private var allStores: [BotStore] {
        accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }
    }

    /// Which of the owner's computers are connected: any one coming online, even while the count stays the same (one drops
    /// as another returns), is "the host connected", when waiting shares go out.
    private var onlineOwned: [String] {
        accounts.ownedComputers.filter { accounts.store(for: $0.id)?.connection == .online }.map(\.id).sorted()
    }

    private var memberStores: [BotStore] {
        accounts.computers.filter { accounts.role(for: $0.id) == .member }
            .compactMap { accounts.store(for: $0.id) }.filter { $0.connection == .online }
    }

    // MARK: rooms

    private struct Room: Identifiable {
        let item: RosterItem
        let store: BotStore
        let team: Bool
        var id: String { CrewRows.rowId(item) }
        var kind: CrewRowKind { item.bot.isGroup ? .group : team ? .team : .agent }
    }

    /// One row of the list: a room, a person from the people store, or the chat of a contact no listed person claims.
    private enum Entry: Identifiable {
        case room(Room)
        case person(CrewPerson)
        case chat(PersonChatRow, pinned: Bool)

        var id: String {
            switch self {
            case .room(let room): room.id
            case .person(let person): person.id
            case .chat(let chat, _): chat.crewId
            }
        }
        var room: Room? { if case .room(let room) = self { room } else { nil } }
        var kind: CrewRowKind { room?.kind ?? .person }
        var isPinned: Bool {
            if case .chat(_, let pinned) = self { pinned } else { room?.item.bot.pinned ?? false }
        }
    }

    /// Person rows of the shown computers. Pending invites are not people.
    private var people: [CrewPerson] {
        PersonChatMatch.distinct(crewPeople.rows(shown: shownIDs), contacts: chats?.ready == true ? chats?.contacts ?? [] : [])
    }

    /// Every shown computer's rooms, together as one crew.
    private var rooms: [Room] {
        accounts.roster.filter { shownIDs.contains($0.ref.computerId) }.compactMap { item in
            accounts.store(for: item.ref.computerId).map {
                Room(item: item, store: $0, team: accounts.role(for: item.ref.computerId) == .member)
            }
        }
    }

    /// Where this computer sits in the order kept on this iPhone.
    private func computerIndex(_ id: ComputerID) -> Int { accounts.computers.firstIndex { $0.id == id } ?? 0 }

    private var frozen: Bool { touching || scrolling || lifted != nil }

    /// A person with a chat sorts by their last message, not by when they were last seen.
    private func personOrderItem(_ person: CrewPerson) -> CrewOrderItem {
        var item = person.orderItem
        if let at = chatRow(for: person)?.at, at > 0 { item.lastAt = at }
        return item
    }

    private var computedOrder: [String] {
        let items = rooms.map { CrewRows.orderItem($0.item, computerIndex: computerIndex($0.item.ref.computerId)) } + people.map(personOrderItem)
            + unmatchedChats.map { $0.orderItem(pinned: chatPinned($0)) }
        return CrewOrder.sorted(items, mode: mode)
    }

    private var trimmedQuery: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var searching: Bool { !trimmedQuery.isEmpty }

    private func ordered(_ all: [Entry]) -> [Entry] {
        let byId = Dictionary(all.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return hold.resolved(computed: computedOrder, frozen: frozen).compactMap { byId[$0] }
    }

    /// What the dock's box found, best first (empty when nothing is typed).
    private func found(_ all: [Entry]) -> [CrewSearchHit] {
        guard searching else { return [] }
        let entries = ordered(all).map { entry -> CrewSearchEntry in
            switch entry {
            case .room(let room): CrewRows.searchEntry(room.item, store: room.store, team: room.team)
            case .person(let person): CrewSearchEntry(id: person.id, kind: .team, name: person.person.name, status: person.rowModel.status ?? "")
            case .chat(let chat, _): CrewSearchEntry(id: entry.id, kind: .team, name: chat.name, status: chat.line)
            }
        }
        return CrewSearch.hits(entries, query: trimmedQuery)
    }

    /// The rooms as shown: the crew's order, or the dock's ranking while something is typed.
    private func displayed(_ all: [Entry], found hits: [CrewSearchHit]? = nil) -> [Entry] {
        guard searching else {
            let label = activeLabel(all)
            // A label is a room's; a person or a chat has none, so choosing one leaves them out.
            return ordered(all).filter { $0.room.map { RoomLabels.matches($0.item.bot, label: label) } ?? (label == nil) }
        }
        let byId = Dictionary(all.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return (hits ?? found(all)).compactMap { byId[$0.id] }
    }

    /// The chosen label, unless no room carries it any more (it was removed or the room deleted).
    private func activeLabel(_ all: [Entry]) -> String? {
        labelFilter.flatMap { RoomLabels.inUse(all.compactMap { $0.room?.item.bot }).contains($0) ? $0 : nil }
    }

    /// Where opening a result lands: the message the match was in, by room.
    private func landing(_ hits: [CrewSearchHit]) -> [String: CrewSearchMessage] {
        Dictionary(hits.compactMap { hit in hit.message.map { (hit.id, $0) } }, uniquingKeysWith: { first, _ in first })
    }

    /// The results under their headers, once the list has scrolled.
    private func sections(_ hits: [CrewSearchHit], in shown: [Entry]) -> [(group: CrewSearchGroup, rooms: [Entry])] {
        guard searching, grouped else { return [] }
        let byId = Dictionary(shown.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return CrewSearch.grouped(hits).map { ($0.group, $0.hits.compactMap { byId[$0.id] }) }
    }

    /// A slept room's state as the sleep tracking reads it.
    private struct SleepProbe: Equatable {
        let id: String
        let working: Bool
        let lastAt: Int64
    }

    private var sleepProbe: [SleepProbe] {
        rooms.filter { sleepers[$0.id] != nil }.map { SleepProbe(id: $0.id, working: $0.item.bot.isWorking, lastAt: $0.item.bot.lastAt) }
    }

    private func observeSleepers() {
        let present = Set(rooms.map(\.id))
        for probe in sleepProbe { sleepers[probe.id]?.observe(working: probe.working, lastAt: probe.lastAt) }
        sleepers = sleepers.filter { present.contains($0.key) && !$0.value.awake }
    }

    /// Sleep: ends what the agent is doing (nothing to end when it is idle) and shows it asleep until it next works.
    private func sleep(_ room: Room) {
        let bot = room.item.bot
        guard sleepers[room.id] == nil else { return }
        if bot.isWorking || bot.needsInput { room.store.stop(bot.id) }
        sleepers[room.id] = CrewSleep(lastAt: bot.lastAt)
    }

    // MARK: body

    var body: some View {
        let all = rooms.map(Entry.room) + people.map(Entry.person) + unmatchedChats.map { Entry.chat($0, pinned: chatPinned($0)) }
        let hits = found(all)
        let shown = displayed(all, found: hits)
        let landing = landing(hits)
        // The chip narrows the list; a search looks through everything.
        let listed = searching ? shown : shown.filter { filter.shows($0.kind) }
        let pinned = searching ? [] : listed.compactMap(\.room).filter { $0.item.bot.pinned }
        let rest = searching ? listed : listed.filter { !$0.isPinned }
        ZStack(alignment: .top) {
            SkyBackground(.home)
            crewList(all: all, shown: listed, pinned: pinned, rest: rest, landing: landing, sections: sections(hits, in: shown))
        }
        .safeAreaInset(edge: .top, spacing: 0) { topBar }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 8) {
                AccessBanners()
                dock(first: listed.lazy.compactMap(\.room).first, landing: landing)
            }
            .padding(.bottom, 4)
            // Swallow taps in the dock's gaps so they never reach a room scrolling beneath it.
            .background(Color.clear.contentShape(Rectangle()).onTapGesture {})
        }
        .toolbar(.hidden, for: .navigationBar)
        .task(id: peopleKey) { await crewPeople.load(allStores) }
        .onChange(of: onlineOwned) { old, now in if !Set(now).subtracting(old).isEmpty { Task { await chats?.flushShareOutbox() } } }
        // Launch and foreground: a share waiting for a sleeping Mac goes out with the same request id, tried again with a backoff
        // while the app is active, since the connection comes back after the instant of launch or foreground.
        .task(id: scenePhase) {
            chats?.shareHost = { [accounts] id in await ShareAgents.host(for: id, accounts: accounts) }
            guard scenePhase == .active else { return }
            await chats?.refresh()
            await chats?.retryShareOutbox()
        }
        .onChange(of: app.showPeopleChat, initial: true) { _, on in showPeopleIfAsked(on) }
        .onChange(of: peopleChip) { _, shown in
            if !shown, filter == .people { filter = .all }
            showPeopleIfAsked(shown && app.showPeopleChat)
        }
        .onChange(of: computedOrder, initial: true) { _, _ in syncOrder() }
        .onChange(of: frozen) { _, _ in syncOrder() }
        .onChange(of: query) { _, new in
            grouped = false
            if new.isEmpty { goesPick = nil }
        }
        .onChange(of: sleepProbe) { _, _ in observeSleepers() }
        .modifier(HomeSheets(
            editing: $editing, editingGroup: $editingGroup, confirmDelete: $confirmDelete, newChat: $newChat,
            botSheet: $botSheet, sharingAgent: $sharingAgent, personTarget: $personTarget, crewPeople: crewPeople,
            crewShown: tab == .crew, allStores: allStores, query: $query, files: $files, picking: $picking, calling: $calling,
            pickingPhotos: $pickingPhotos, photoItems: $photoItems, pickingFiles: $pickingFiles, pickingCamera: $pickingCamera,
            pickChoices: pickChoices(for:), addPhotos: addPhotos, addFiles: addFiles, addCamera: { append(HomeAttachments.photos([$0])) }))
    }

    /// Reloads the people when a computer comes online or goes.
    private var peopleKey: String { allStores.map { "\($0.computer.id):\($0.connection)" }.joined(separator: ",") }

    /// A guest account (joined by invite only) owns no computer, so it has no people store and no People chip.
    /// The one who invited an invitee is a person in Crew too, so the chip shows for them without a people store.
    /// The You page's People card asked for the People chip. The ask waits until the chip exists (the people lists load
    /// after launch), then clears.
    private func showPeopleIfAsked(_ asked: Bool) {
        guard asked, peopleChip else { return }
        filter = .people
        app.showPeopleChat = false
    }

    private var peopleChip: Bool {
        InviteeCrew.showsPeopleChip(ownsComputer: !allStores.isEmpty, peopleAvailable: crewPeople.available,
                                    hasInviterChat: unmatchedChats.contains { $0.pinned })
    }

    private func crewList(all: [Entry], shown: [Entry], pinned: [Room], rest: [Entry], landing: [String: CrewSearchMessage],
                          sections: [(group: CrewSearchGroup, rooms: [Entry])]) -> some View {
        List {
            Group {
                if !searching {
                    ForEach(shownStores, id: \.computer.id) { updateCard($0) }
                    machineChips
                    chips(all)
                    // A computer waiting for an update has its card instead; its bots aren't known yet.
                    if all.compactMap(\.room).isEmpty && shownStores.allSatisfy({ $0.mismatch == nil && $0.cacheLoaded }) {
                        EmptyRoster(canCreate: allStores.contains { $0.mismatch == nil }, hasComputer: !accounts.computers.isEmpty,
                                    create: newBot, showComputers: { app.showComputers = true })
                    }
                    needsYourOK
                    // Pinned chats sit above the pinned rooms and are never dragged.
                    ForEach(shown.filter { $0.isPinned && $0.room == nil }) { entryRow($0, in: [], landing: landing) }
                }
                if !searching && !all.isEmpty && shown.isEmpty {
                    Text(filter == .people ? "Nobody here yet." : "Nothing here yet.")
                        .kithText(.body).foregroundStyle(Palette.muted)
                        .padding(.horizontal, KithSpacing.gutter).padding(.vertical, 18)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                if searching && shown.isEmpty {
                    Text(goesRoute.searchHint)
                        .kithText(.body).foregroundStyle(Palette.muted)
                        .padding(.horizontal, KithSpacing.gutter).padding(.vertical, 18)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                if searching && grouped {
                    ForEach(sections, id: \.group) { section in
                        Text(section.group.title)
                            .kithText(.secondary).fontWeight(.semibold)
                            .foregroundStyle(Palette.muted)
                            .padding(.horizontal, KithSpacing.gutter)
                            .padding(.top, 10)
                            .padding(.bottom, 4)
                            .accessibilityAddTraits(.isHeader)
                        ForEach(section.rooms) { entryRow($0, in: section.rooms.compactMap(\.room), landing: landing) }
                    }
                } else if !searching && mode == .automatic {
                    // One list, so a room dragged up into the pinned ones can be pinned there.
                    ForEach(pinned.map(Entry.room) + rest) { entryRow($0, in: $0.isPinned ? pinned : rest.compactMap(\.room), landing: landing) }
                        .onMove(perform: moveAutomatic(pinned: pinned, rest: rest))
                } else {
                    ForEach(pinned) { row($0, in: pinned, landing: landing) }
                        .onMove(perform: movePinned(pinned))
                    ForEach(rest) { entryRow($0, in: rest.compactMap(\.room), landing: landing) }
                        .onMove(perform: searching ? nil : moveRest(pinned: pinned, rest: rest))
                }
                if !searching && (filter == .all || filter == .agents) { inviteeHint }
            }
            .listRowInsets(EdgeInsets())
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .contentMargins(.bottom, 16, for: .scrollContent)
        .environment(\.defaultMinListRowHeight, 0)
        .scrollDismissesKeyboard(.immediately)
        .onDisappear { dictation.stop() }
        .onScrollPhaseChange { _, phase in
            scrolling = phase != .idle
            if searching && phase == .interacting { grouped = true }
        }
        .simultaneousGesture(DragGesture(minimumDistance: 0).updating($touching) { _, state, _ in state = true })
        .refreshable {
            for computer in accounts.computers { accounts.store(for: computer.id)?.restartStream() }
            await crewPeople.load(allStores)
            await accounts.refreshCloud()
            await chats?.refresh()
        }
    }

    private func syncOrder() {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { hold.update(computed: computedOrder, frozen: frozen) }
    }

    // MARK: top bar

    private var topBar: some View {
        HomeTopBar(tab: $tab) {
            TopGlassMenu("New chat") {
                Button("Add people", systemImage: "person.badge.plus") { app.openAddPeople() }
                    .disabled(!app.canAddPeople)
                Button("New agent", systemImage: "plus.square", action: newBot)
                    .disabled(!allStores.contains { $0.mismatch == nil })
                Button("New group", systemImage: "person.2", action: newGroup)
                    .disabled(onlineStores.isEmpty)
                ForEach(memberStores, id: \.computer.id) { store in
                    Button("New chat on \(store.hostName)", systemImage: "square.and.pencil") { newChat = ChatTarget(store: store) }
                }
            }
            // A computer that needs an update can't take a new bot; adding people needs only the account.
            .disabled(!app.canAddPeople && !allStores.contains { $0.mismatch == nil } && memberStores.isEmpty)
        }
    }

    // MARK: rows

    @ViewBuilder private func entryRow(_ entry: Entry, in section: [Room], landing: [String: CrewSearchMessage]) -> some View {
        switch entry {
        case .room(let room): row(room, in: section, landing: landing)
        case .person(let person): personRow(person)
        case .chat(let chat, _): chatListRow(chat)
        }
    }

    // MARK: person chats

    /// The chat with a listed person, when the cloud knows them as a contact.
    private func chatRow(for person: CrewPerson) -> PersonChatRow? {
        guard let chats, chats.ready, let contact = PersonChatMatch.contact(for: person.person, in: chats.contacts) else { return nil }
        return chats.row(for: contact, person: person.person)
    }

    /// Contacts no listed person claims, such as Kai in an invited person's Crew, or everyone while the Mac's list can't load.
    private var unmatchedChats: [PersonChatRow] {
        #if DEBUG
        if DemoScreens.isInvitee { return [DemoScreens.inviteeKaiChat] }
        #endif
        guard let chats, chats.ready else { return [] }
        let unclaimed = Set(PersonChatMatch.unmatched(chats.contacts, people: people.map(\.person)).map(\.contactId))
        return chats.rows.filter { unclaimed.contains($0.contactId) && $0.worthARow }
    }

    private func chatPinned(_ chat: PersonChatRow) -> Bool {
        InviteeCrew.isPinned(contactId: chat.contactId,
                             byDefault: InviteeCrew.pinnedByDefault(invitedMe: chat.pinned, ownsComputer: !accounts.ownedComputers.isEmpty),
                             pinned: InviteeCrew.parse(pinnedChats), unpinned: InviteeCrew.parse(unpinnedChats))
    }

    private func setChatPinned(_ chat: PersonChatRow, _ pinned: Bool) {
        var yes = InviteeCrew.parse(pinnedChats), no = InviteeCrew.parse(unpinnedChats)
        InviteeCrew.setPinned(pinned, contactId: chat.contactId, pinned: &yes, unpinned: &no)
        pinnedChats = InviteeCrew.store(yes)
        unpinnedChats = InviteeCrew.store(no)
    }

    /// The owner of a computer this account was invited to, as the shared agents' rows name them.
    private func ownerName(_ store: BotStore) -> String {
        let inviter = chats?.ready == true ? chats?.contacts.first { $0.role == .invitee }.map { PersonChatNames.display($0) } : nil
        return InviteeCrew.owner(roomOwner: store.myRooms.values.compactMap(\.ownerName).first, inviter: inviter, computerName: store.hostName)
    }

    /// "From Kai · can work" under an agent shared by the owner of a computer this account was invited to.
    private func sharedLine(_ room: Room) -> String? {
        let bot = room.item.bot
        guard room.team, !bot.isGroup, !bot.isReadOnly else { return nil }
        let role = AccessLevel.agentRole(bot.hqAgent ?? bot.id, granted: room.store.hello?.grantedAgents)
        return InviteeCrew.subtitle(owner: ownerName(room.store), role: role)
    }

    /// The end of Crew for someone who owns no computer.
    @ViewBuilder private var inviteeHint: some View {
        if allStores.isEmpty, let store = shownStores.first(where: { accounts.role(for: $0.computer.id) == .member }) {
            let shared = rooms.filter { $0.team && !$0.item.bot.isGroup }.count
            Text(InviteeCrew.hint(owner: ownerName(store), sharedAgents: shared))
                .kithText(.body).foregroundStyle(Palette.muted)
                .padding(.horizontal, KithSpacing.gutter).padding(.vertical, 18)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func chatModel(_ chat: PersonChatRow, base: CrewRowModel? = nil) -> CrewRowModel {
        var model = base ?? CrewRowModel(id: chat.crewId, shape: .person(personId: chat.contactId, name: chat.name), name: chat.name)
        model.status = chat.line
        model.trailing = chat.at > 0 ? PersonChatTime.rowLabel(for: chat.at) : nil
        model.count = chat.unread
        model.dimmed = model.dimmed || chat.removed
        return model
    }

    private func chatListRow(_ chat: PersonChatRow) -> some View {
        Button { accounts.selection = PersonChatRoute.ref(chat.contactId) } label: { CrewRow(chatModel(chat)) }
            .buttonStyle(ChatRowPressStyle())
            .contextMenu {
                if chat.pinned {
                    let pinned = chatPinned(chat)
                    Button(pinned ? "Unpin" : "Pin", systemImage: pinned ? "pin.slash" : "pin") { setChatPinned(chat, !pinned) }
                }
            }
            .alignmentGuide(.listRowSeparatorLeading) { _ in KithSpacing.gutter + 48 + 14 }
            .listRowSeparator(.visible)
            .listRowSeparatorTint(Palette.ink.opacity(0.08))
    }

    /// A person with a chat opens it (the page is one tap further, from its header or a long press); one without opens
    /// their sheet (`CrewPersonDestination`).
    private func personRow(_ person: CrewPerson) -> some View {
        let chat = chatRow(for: person)
        let page = { personTarget = CrewPersonTarget(computerId: person.computerId, personId: person.person.personId) }
        return Button {
            if let chat { accounts.selection = PersonChatRoute.ref(chat.contactId) } else { page() }
        } label: {
            CrewRow(chat.map { chatModel($0, base: person.rowModel) } ?? person.rowModel)
        }
        .buttonStyle(ChatRowPressStyle())
        .contextMenu {
            if chat != nil { Button("Open \(person.person.name)'s page", systemImage: "person.crop.circle", action: page) }
        }
        .alignmentGuide(.listRowSeparatorLeading) { _ in KithSpacing.gutter + 48 + 14 }
        .listRowSeparator(.visible)
        .listRowSeparatorTint(Palette.ink.opacity(0.08))
    }

    private func row(_ room: Room, in section: [Room], landing: [String: CrewSearchMessage]) -> some View {
        let item = room.item, bot = item.bot
        let reorderable = !searching && CrewOrder.canReorder(pinned: bot.pinned, mode: mode)
        let draggable = reorderable || (!searching && !bot.isReadOnly && CrewOrder.canDragToPin(pinned: bot.pinned, mode: mode))
        let message = landing[room.id]
        let card = RoundedRectangle(cornerRadius: 16, style: .continuous)
        // A plain button instead of a NavigationLink: same push, no chevron.
        return Button { open(item.ref, focus: message?.id) } label: {
            CrewRow(rowModel(room, found: message))
        }
        .buttonStyle(ChatRowPressStyle())
        .background(lifted == room.id ? Palette.surface : .clear, in: card)
        .contentShape([.dragPreview, .contextMenuPreview], card)
        .modifier(LiftIfReorderable(reorderable: draggable) { lift(room.id) })
        .alignmentGuide(.listRowSeparatorLeading) { _ in KithSpacing.gutter + 48 + 14 }
        .listRowSeparator(.visible)
        .listRowSeparatorTint(Palette.ink.opacity(0.08))
        .accessibilityLabel(accessibilityName(room))
        .accessibilityActions {
            if reorderable {
                Button("Move up") { shift(room, by: -1, in: section) }
                Button("Move down") { shift(room, by: 1, in: section) }
            }
        }
        .contextMenu { menu(room) }
    }

    private func rowModel(_ room: Room, found message: CrewSearchMessage?) -> CrewRowModel {
        var model = CrewRows.model(for: room.item, store: room.store, team: room.team, asleep: sleepers[room.id] != nil)
        // A result found in what was said shows the line it was found in.
        if let message { model.status = MessagePreview.text(message.text) }
        else if !room.item.bot.isWorking, !room.item.bot.needsInput, let line = sharedLine(room) {
            model.status = line
            model.withPerson = nil
        }
        return model
    }

    private func accessibilityName(_ room: Room) -> String {
        accounts.computers.count > 1 ? "\(room.item.bot.name), on \(room.store.hostName)" : room.item.bot.name
    }

    @ViewBuilder private func menu(_ room: Room) -> some View {
        if room.item.bot.isReadOnly {
            readOnlyMenu(room.item, store: room.store)
        } else {
            // On someone else's computer a member gets only what the host allows (see `ChatMenu`), like the Mac's right-click.
            switch ChatMenu.row(isOwner: accounts.role(for: room.item.ref.computerId) == .owner, isGroup: room.item.bot.isGroup) {
            case .owner: fullMenu(room)
            case .markRead: Button("Mark as read", systemImage: "checkmark.message") { room.store.markAllRead(room.item.bot.id) }
            case .none: EmptyView()
            }
        }
    }

    /// A bot from outside's chat is read-only. Keeping it tidy is the computer owner's (a member owner has no say on the row).
    @ViewBuilder private func readOnlyMenu(_ item: RosterItem, store: BotStore) -> some View {
        let bot = item.bot
        if accounts.role(for: item.ref.computerId) == .owner {
            Button("Mark as read", systemImage: "checkmark.message") { store.markAllRead(bot.id) }
            Button("Hide from list", systemImage: "eye.slash") { store.setHidden(bot, true) }
        }
    }

    @ViewBuilder private func fullMenu(_ room: Room) -> some View {
        let item = room.item, store = room.store, bot = item.bot
        Button(bot.pinned ? "Unpin" : "Pin", systemImage: bot.pinned ? "pin.slash" : "pin") { store.setPinned(bot, !bot.pinned) }
        Menu("Colour", systemImage: "paintpalette") {
            ForEach(AvatarPalette.colors) { swatch in
                Button { store.setAvatarColor(bot, swatch.stored) } label: {
                    Label(swatch.label, systemImage: AvatarPalette.pick(bot.avatarColor) == swatch.id ? "checkmark" : "circle.fill")
                }
            }
        }
        if bot.isGroup {
            Button("Edit group", systemImage: "person.2") { editingGroup = GroupTarget(computerId: item.ref.computerId, group: bot) }
        } else {
            Button("Edit profile", systemImage: "pencil") { editing = EditTarget(computerId: item.ref.computerId, draft: BotDraft(bot)) }
        }
        if accounts.role(for: item.ref.computerId) == .owner, store.connection == .online, !bot.isGroup,
           let agent = bot.hqAgent, AgentShare.canShare(hqAgent: agent) {
            Button("Share access…", systemImage: "person.badge.plus") { sharingAgent = ShareAgentTarget(store: store, agent: agent, name: bot.name) }
        }
        // Agents only: a group or a team room has no single agent to put to sleep.
        if !bot.isGroup, !room.team {
            Button("Sleep", systemImage: "moon.zzz") { sleep(room) }
                .disabled(sleepers[room.id] != nil)
        }
        Button("Mark as read", systemImage: "checkmark.message") { store.markAllRead(bot.id) }
        Button("Hide from list", systemImage: "eye.slash") { store.setHidden(bot, true) }
        Divider()
        Button("Delete", systemImage: "trash", role: .destructive) { confirmDelete = item }
    }

    /// A card lane's or a guest's chat opens its waiting card (see `AppStore.openBot`).
    /// `focus` is a message the search found: the chat lands on it, and the query stays so Back returns to the results.
    private func open(_ ref: BotReference, focus: String? = nil) {
        dictation.stop()
        accounts.store(for: ref.computerId)?.focusEntry = focus.map { .init(chat: ref.botId, entry: $0) }
        if focus == nil { query = "" }
        app.openBot(ref)
    }

    /// The system asks for a row's item as it lifts; the row shows as lifted until it lets go.
    private func lift(_ id: String) -> NSItemProvider {
        lifted = id
        return LiftItem { Task { @MainActor in if lifted == id { lifted = nil } } }
    }

    // MARK: order

    /// Writes a dragged order to each computer as before: its own bots, in an order the host syncs to every device.
    /// `unpinned` is nil when only the pinned rooms moved, so Automatic never overwrites the stored manual order.
    private func writeOrder(pinned: [Room], unpinned: [Room]?) {
        for store in shownStores {
            let id = store.computer.id
            let base = store.roster
            let basePinned = base.filter(\.pinned).map(\.id)
            let newPinned = pinned.filter { $0.item.ref.computerId == id }.map { $0.item.bot.id }
            let rest = unpinned?.filter { $0.item.ref.computerId == id }.map { $0.item.bot.id } ?? base.filter { !$0.pinned }.map(\.id)
            let ids = (newPinned.isEmpty ? basePinned : newPinned) + rest
            if ids != base.map(\.id) { store.reorder(ids) }
        }
    }

    private func movePinned(_ pinned: [Room]) -> ((IndexSet, Int) -> Void)? {
        { source, destination in
            var after = pinned
            after.move(fromOffsets: source, toOffset: destination)
            writeOrder(pinned: after, unpinned: nil)
        }
    }

    /// Automatic: pinned and the rest are one list. Dragging a room up into the pinned ones pins it there (saved as
    /// the Pin menu item saves it, then the pinned order); the unpinned order is never written.
    private func moveAutomatic(pinned: [Room], rest: [Entry]) -> (IndexSet, Int) -> Void {
        { source, destination in
            guard let from = source.first else { return }
            switch CrewOrder.drop(pinnedCount: pinned.count, source: from, destination: destination) {
            case let .reorderPinned(from, to):
                var after = pinned
                after.move(fromOffsets: IndexSet(integer: from), toOffset: to)
                writeOrder(pinned: after, unpinned: nil)
            case let .pin(index, at):
                // A person can't be pinned in Phase 1: pins are a host setting on a bot.
                guard rest.indices.contains(index), let room = rest[index].room, !room.item.bot.isReadOnly else { return }
                room.store.setPinned(room.item.bot, true)
                var after = pinned
                after.insert(room, at: min(at, after.count))
                writeOrder(pinned: after, unpinned: nil)
            case .ignore:
                break
            }
        }
    }

    /// People and chats can sit between rooms (Manual puts them last, but a held order need not), so a drop counts
    /// only among the rooms.
    private func moveRest(pinned: [Room], rest: [Entry]) -> (IndexSet, Int) -> Void {
        { source, destination in
            guard let move = CrewOrder.roomMove(isRoom: rest.map { $0.room != nil }, source: source, destination: destination) else { return }
            var after = rest.compactMap(\.room)
            after.move(fromOffsets: move.source, toOffset: move.destination)
            writeOrder(pinned: pinned, unpinned: after)
        }
    }

    /// VoiceOver's Move up / Move down.
    private func shift(_ room: Room, by offset: Int, in section: [Room]) {
        guard let i = section.firstIndex(where: { $0.id == room.id }), section.indices.contains(i + offset) else { return }
        var after = section
        after.swapAt(i, i + offset)
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
            if room.item.bot.pinned {
                writeOrder(pinned: after, unpinned: nil)
            } else {
                writeOrder(pinned: rooms.filter { $0.item.bot.pinned }, unpinned: after)
            }
        }
    }

    // MARK: top of the list

    @ViewBuilder private func updateCard(_ store: BotStore) -> some View {
        if let mismatch = store.mismatch {
            UpdateNeededCard(store: store, mismatch: mismatch)
                .padding(.horizontal, KithSpacing.gutter)
                .padding(.vertical, 8)
                .transition(.opacity)
        }
    }

    /// Machines show only when something is wrong with one: a chip that opens Computers.
    @ViewBuilder private var machineChips: some View {
        let trouble = shownStores.filter { $0.mismatch == nil && ($0.isOffline || $0.shownConnection == .connecting) }
        if !trouble.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(trouble, id: \.computer.id) { store in
                        Button { app.showComputers = true } label: {
                            HStack(spacing: 6) {
                                Text(store.hostName).kithText(.secondary).foregroundStyle(Palette.ink).lineLimit(1)
                                StatusChip(store.isOffline ? .macUnreachable : .catchingUp)
                            }
                            .padding(.horizontal, 12).padding(.vertical, 6)
                            .kithGlass(in: Capsule(), interactive: true)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("\(store.hostName), \(store.connectionLabel). Opens Computers")
                    }
                }
                .padding(.horizontal, KithSpacing.gutter)
            }
            .padding(.vertical, 4)
        }
    }

    /// The chips: All, People, Agents, Groups; then the labels rooms use, and New room (the group-creation page).
    @ViewBuilder private func chips(_ all: [Entry]) -> some View {
        let labels = RoomLabels.inUse(all.compactMap { $0.room?.item.bot })
        let active = activeLabel(all)
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(CrewFilter.available(hasPeople: peopleChip), id: \.self) { option in
                    chip(option.title, selected: option == filter && active == nil) {
                        filter = option
                        labelFilter = nil
                    }
                }
                ForEach(labels, id: \.self) { label in
                    chip(label, selected: label == active) { labelFilter = label == active ? nil : label }
                        .accessibilityLabel("Label \(label)")
                }
                if !labels.isEmpty {
                    Button(action: newGroup) {
                        Label("New room", systemImage: "plus").kithText(.secondary).foregroundStyle(Palette.ink)
                            .padding(.horizontal, 12).padding(.vertical, 6)
                            .kithGlass(in: Capsule(), interactive: true)
                    }
                    .buttonStyle(.plain)
                    .disabled(onlineStores.isEmpty)
                }
            }
            .padding(.horizontal, KithSpacing.gutter)
        }
        .padding(.top, 10).padding(.bottom, 4)
    }

    private func chip(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).kithText(.secondary)
                .foregroundStyle(selected ? Palette.background : Palette.ink)
                .lineLimit(1)
                .padding(.horizontal, 12).padding(.vertical, 6)
                .background(selected ? Palette.ink : Color.clear, in: Capsule())
                .kithGlass(in: Capsule(), interactive: true)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    /// Cards outside this account's chats that wait for its answer (guests' and card lanes'), ahead of the rooms.
    @ViewBuilder private var needsYourOK: some View {
        let waiting = shownStores.flatMap { store in
            accounts.guestPrompts(for: store.computer.id).map { (store, $0) }
        }
        let requests = shownStores.flatMap { store in
            accounts.botRequests(for: store.computer.id).map { (store, $0) }
        }
        if !waiting.isEmpty || !requests.isEmpty {
            Text("Needs your OK")
                .kithText(.secondary).fontWeight(.semibold)
                .foregroundStyle(Palette.muted)
                .padding(.horizontal, KithSpacing.gutter)
                .padding(.top, 10)
                .padding(.bottom, 4)
                .accessibilityAddTraits(.isHeader)
            // Bots from outside first, then the guests' permission cards.
            ForEach(requests, id: \.1.id) { store, bot in
                VStack(alignment: .leading, spacing: 4) {
                    if accounts.computers.count > 1 {
                        Text(store.hostName).kithText(.secondary).foregroundStyle(Palette.muted)
                    }
                    DecisionCard(DecisionCardModel(botRequest: bot, agentName: { AgentName.display($0, in: store.bots.values) }), answering: store.botGuests.deciding[bot.botId]) { option in
                        Task { await store.botGuests.decide(bot, option: option) }
                    }
                }
                .padding(.horizontal, KithSpacing.gutter)
                .padding(.vertical, 4)
                .transition(.opacity)
            }
            ForEach(waiting, id: \.1.id) { store, prompt in
                VStack(alignment: .leading, spacing: 4) {
                    if accounts.computers.count > 1 {
                        Text(store.hostName).kithText(.secondary).foregroundStyle(Palette.muted)
                    }
                    if prompt.entry.data.isSecretCard {
                        SecretPromptCard(prompt: prompt, store: store)
                    } else {
                        DecisionCard(DecisionCardModel(guest: prompt), answering: store.answering[prompt.entry.id]) {
                            store.respond(prompt.entry, option: $0)
                        }
                    }
                }
                .padding(.horizontal, KithSpacing.gutter)
                .padding(.vertical, 4)
                .transition(.opacity)
            }
        }
    }

    // MARK: dock

    /// Return opens a match. Only the labelled Send button starts a session.
    private func dock(first: Room?, landing: [String: CrewSearchMessage]) -> some View {
        let route = goesRoute
        let opens = searching && first != nil && files.isEmpty && route.how != .mention
        let openMatch = {
            guard opens, let first else { return }
            open(first.item.ref, focus: landing[first.id]?.id)
        }
        return ChatDock(text: dockText(openMatch), placeholder: "Find or ask…",
                 hasAttachment: !files.isEmpty,
                 onSend: {
                     dictation.stop()
                     if opens { openMatch() }
                     else if searching { sendNew() }
                     else if !files.isEmpty { picking = .send }
                 },
                 onMic: { dictation.toggle(current: query) { query = $0 } },
                 onCall: { call() },
                 onPhotos: { pickingPhotos = true },
                 onCamera: { if CameraPicker.isAvailable { pickingCamera = true } else { accounts.lastError = "This device has no camera." } },
                 onFiles: { pickingFiles = true },
                 sendStyle: opens ? .open : .word, micListening: dictation.listening,
                 canSend: opens || (searching ? route.canSend : !files.isEmpty)) {
            if searching && !opens { GoesToPill(route: route) { goesPick = $0 } }
            if !files.isEmpty {
                HomeAttachmentChips(files: files) { file in
                    withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { files.removeAll { $0.id == file.id } }
                }
            }
        }
    }

    /// Where the typed words go: the owner's own agents only (no groups, no outside bots).
    private var goesRoute: GoesTo {
        let selected = accounts.selection
        let agents = rooms.filter { !$0.item.bot.isGroup && $0.item.bot.botGuest == nil }.map {
            GoesToAgent(key: $0.id, name: $0.item.bot.name, lastAt: $0.item.bot.lastAt, selected: $0.item.ref == selected)
        }
        return GoesTo.route(agents, query: query, override: goesPick)
    }

    /// Return at the end of the text submits it; the box is otherwise a plain field.
    private func dockText(_ submit: @escaping () -> Void) -> Binding<String> {
        Binding(get: { query }, set: { new in
            if new.hasSuffix("\n"), String(new.dropLast()) == query { submit() } else { query = new }
        })
    }

    /// One agent is called straight away; with several, the person picks.
    private func call() {
        dictation.stop()
        guard calling == nil, picking == nil else { return }
        let agents = rooms.filter { !$0.item.bot.isGroup }
        if agents.count == 1, let only = agents.first { startCall(only.store, only.item.bot.id) } else { picking = .call }
    }

    private func startCall(_ store: BotStore, _ botId: String) {
        dictation.stop()
        if let block = HomeCallCover.block(store: store, botId: botId) {
            store.lastError = block
        } else {
            calling = CallTarget(store: store, botId: botId)
        }
    }

    /// The agents to pick from, for a new session or a call.
    private func pickChoices(for pick: AgentPick) -> [PickAgentSheet.Choice] {
        displayedAgents.map { room in
            PickAgentSheet.Choice(model: CrewRows.model(for: room.item, store: room.store, team: room.team)) {
                switch pick {
                case .call: startCall(room.store, room.item.bot.id)
                case .send: startSession(with: room)
                }
            }
        }
    }

    private var displayedAgents: [Room] { displayed(rooms.map(Entry.room)).compactMap(\.room).filter { !$0.item.bot.isGroup } }

    /// A new session with the agent: what was typed and attached goes out as its first message, then its chat opens.
    private func startSession(with room: Room, text: String? = nil) {
        let text = text ?? trimmedQuery
        room.store.send(text, to: room.item.bot.id, files: files, newTask: true)
        query = ""
        files = []
        goesPick = nil
        accounts.selection = room.item.ref
    }

    /// Send with words typed: a new session with the agent the pill names. Twice in a row sends once (the box clears).
    private func sendNew() {
        let route = goesRoute
        guard route.canSend, let target = route.target, let room = rooms.first(where: { $0.id == target.key }) else { return }
        startSession(with: room, text: route.text)
    }

    private func append(_ new: [OutgoingFile]) {
        let result = HomeAttachments.accepted(new)
        if let error = result.error { accounts.lastError = error }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { files += result.files }
    }

    private func addPhotos(_ items: [PhotosPickerItem]) {
        Task {
            var images: [Data] = []
            for item in items { if let data = try? await item.loadTransferable(type: Data.self) { images.append(data) } }
            append(HomeAttachments.photos(images))
        }
    }

    private func addFiles(_ urls: [URL]) { append(HomeAttachments.files(from: urls)) }

    // MARK: new things

    /// A group chat gathers bots of one computer (the first one online; more computers are future work).
    private func newGroup() {
        guard let store = onlineStores.first else { return }
        Task {
            // Let the menu fold away before the editor slides up.
            try? await Task.sleep(for: .milliseconds(200))
            editingGroup = GroupTarget(computerId: store.computer.id, group: nil)
        }
    }

    /// A new bot starts on the first computer online; the editor's Computer row can move it.
    private func newBot() {
        guard let store = onlineStores.first ?? allStores.first(where: { $0.mismatch == nil }) else { return }
        editing = EditTarget(computerId: store.computer.id, draft: BotDraft())
    }
}

/// Everything Crew presents: the editors, dialogs and the dock's pickers.
private struct HomeSheets: ViewModifier {
    @Environment(AccountStore.self) private var accounts
    @Binding var editing: EditTarget?
    @Binding var editingGroup: GroupTarget?
    @Binding var confirmDelete: RosterItem?
    @Binding var newChat: BotListView.ChatTarget?
    @Binding var botSheet: BotSheetTarget?
    @Binding var sharingAgent: BotListView.ShareAgentTarget?
    @Binding var personTarget: CrewPersonTarget?
    let crewPeople: CrewPeople
    /// The Feed has its own file importer; only one may be presented at a time.
    let crewShown: Bool
    let allStores: [BotStore]
    @Binding var query: String
    @Binding var files: [OutgoingFile]
    @Binding var picking: AgentPick?
    @Binding var calling: BotListView.CallTarget?
    @Binding var pickingPhotos: Bool
    @Binding var photoItems: [PhotosPickerItem]
    @Binding var pickingFiles: Bool
    @Binding var pickingCamera: Bool
    let pickChoices: (AgentPick) -> [PickAgentSheet.Choice]
    let addPhotos: ([PhotosPickerItem]) -> Void
    let addFiles: ([URL]) -> Void
    let addCamera: (Data) -> Void

    func body(content: Content) -> some View {
        content
            .kithSheet(item: $editing) { target in
                if let store = accounts.store(for: target.computerId) {
                    // A new agent is kith's New agent; an existing bot's profile is the editor.
                    Group {
                        if target.draft.id == nil { NewAgentSheet() } else { BotEditorView(draft: target.draft) }
                    }
                    .environment(store)
                    .onChange(of: store.selection) { _, botId in
                        // A new agent opens its chat, on the computer it was created on.
                        guard let botId else { return }
                        store.selection = nil
                        accounts.selection = BotReference(accountId: accounts.accountId, computerId: target.computerId, botId: botId)
                    }
                }
            }
            .kithSheet(item: $newChat) { target in
                NewChatSheet(store: target.store).environment(accounts)
            }
            .botSheets($botSheet, viewer: .owner)
            .kithSheet(item: $sharingAgent) { target in
                ShareAgentSheet(store: target.store, agent: target.agent, name: target.name)
            }
            .kithSheet(item: $personTarget) { target in
                CrewPersonDestination(target: target, people: crewPeople)
            }
            .kithSheet(item: $editingGroup) { target in
                if let store = accounts.store(for: target.computerId) {
                    GroupEditorView(group: target.group)
                        .environment(store)
                        .onChange(of: store.selection) { _, botId in
                            guard let botId else { return }
                            store.selection = nil
                            accounts.selection = BotReference(accountId: accounts.accountId, computerId: target.computerId, botId: botId)
                        }
                }
            }
            .kithSheet(item: $picking) { pick in
                PickAgentSheet(title: pick.title, choices: pickChoices(pick))
            }
            .fullScreenCover(item: $calling) { target in
                HomeCallCover(store: target.store, botId: target.botId) { calling = nil }
            }
            .kithDialog("Delete \(confirmDelete?.bot.name ?? "agent")?",
                          isPresented: Binding(get: { confirmDelete != nil }, set: { if !$0 { confirmDelete = nil } }),
                          message: confirmDelete?.bot.isGroup == true ? "Its bots and their own chats stay." : "Its chats, memory and files go, and its routines stop. Files it changed on your computer stay.") { // pronoun-ok: about bots, agents or things
                let item = confirmDelete
                return [DialogAction(item?.bot.isGroup == true ? "Delete group chat" : "Delete \(item?.bot.name ?? "agent")", destructive: true) {
                    if let item { accounts.store(for: item.ref.computerId)?.delete(item.bot) }
                }]
            }
            .photosPicker(isPresented: $pickingPhotos, selection: $photoItems, maxSelectionCount: 10, matching: .images)
            .onChange(of: photoItems) { _, items in
                guard !items.isEmpty else { return }
                photoItems = []
                addPhotos(items)
            }
            // SwiftUI presents only one file importer in the stack: while a chat is pushed over Crew, its composer's
            // must be the only one, or + → Files there does nothing.
            .background {
                if accounts.selection == nil && crewShown {
                    Color.clear.fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                        if case .success(let urls) = result { addFiles(urls) }
                    }
                }
            }
            .fullScreenCover(isPresented: $pickingCamera) {
                CameraPicker(picked: addCamera).ignoresSafeArea()
            }
    }
}

private struct GroupTarget: Identifiable {
    let id = UUID()
    let computerId: ComputerID
    let group: Bot?
}

private struct EditTarget: Identifiable {
    let id = UUID()
    let computerId: ComputerID
    let draft: BotDraft
}
