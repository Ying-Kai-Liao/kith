import KithKit
import SwiftUI

/// A group room's info, on the v5 inner-page shell (a sheet root): the people in it, its agents and the bots someone
/// brought in, and the way to add more. An agent or bot opens its own page; a bot's page ends with Remove.
/// Adding a bot is the owner's yes in a sheet, not an alert: the card says what the bot will see. The owner also
/// sets the room's notifications here (the `notify` setting, as an agent's Advanced page does).
/// The owner also sees each agent's roles as the line under its name, the roles nobody holds among the agents, and the
/// group's Routines after them (hidden while the host has no group routines); the members' view has none of it.
public struct RoomInfoView: View {
    @Environment(BotStore.self) private var model
    let groupId: String
    @State private var adding: Bool
    @State private var editing = false
    @State private var roomPeople: RoomPeopleStore?
    @State private var addingPerson: PersonPreset?
    @State private var opened: String?
    @State private var choosingAdd = false
    @State private var pickingProject = false
    /// The owner's roles and routines for this room (nil for anyone else).
    @State private var groupRoutines: GroupRoutinesStore?
    @State private var openedRoutine: String?
    @State private var creatingRoutine = false
    @State private var choosingRole: GroupRole?

    /// `opened` is the member page already pushed (the demo shots).
    public init(groupId: String, adding: Bool = false, opened: String? = nil) {
        self.groupId = groupId
        _adding = State(initialValue: adding)
        _opened = State(initialValue: opened)
    }

    private var group: Bot? { model.bots[groupId] }

    public var body: some View {
        NavigationStack { page }
            .modifier(GroupRoutineSheets(store: groupRoutines, group: group, creating: $creatingRoutine, choosing: $choosingRole))
            .kithSheet(isPresented: $adding) { if let group { AddToRoomSheet(group: group) } }
            .kithSheet(isPresented: $editing) { GroupEditorView(group: group) }
            .kithSheet(item: $addingPerson) { preset in
                if let group, let roomPeople { AddPersonSheet(group: group, store: roomPeople, preset: preset.personId == nil && !preset.giveOnly ? nil : preset) }
            }
            .task {
                // Only the owner reads a room's people; refreshed when Room info opens and after every change.
                guard model.isOwner, roomPeople == nil else { return }
                let store = RoomPeopleStore.forEditor(room: groupId, store: model)
                roomPeople = store
                await store.load()
            }
            .task {
                guard model.isOwner, groupRoutines == nil else { return }
                let store = GroupRoutinesStore(room: groupId) { [weak model] in model?.client }
                groupRoutines = store
                await store.load()
            }
    }

    private var peopleOn: Bool {
        guard let roomPeople else { return false }
        return roomPeople.enabled == true && !roomPeople.people.unsupported
    }

    private var page: some View {
        let agents = group.map { model.members(of: $0) } ?? []
        let bots = group.map { model.guestMembers(of: $0) } ?? []
        return InnerPage(group?.name ?? "Room", root: true, thing: true) {
            roomPicture(agents)
        } context: {
            PageContextLine(countLine(agents: agents.count, bots: bots.count))
        } content: {
            project
            people
            PageSection("Agents") {
                if agents.isEmpty && bots.isEmpty {
                    PageEmptyLine("No agents in this room yet.")
                } else {
                    PageGrid {
                        ForEach(agents) { agent in
                            // The roles it holds say more than its description does: they are the line under its name.
                            PageRow(title: agent.name, subtitle: groupRoutines?.view.roleLine(for: agent.id) ?? agent.description,
                                    trailing: .chevron, open: { opened = agent.id }) {
                                CharacterAvatar(bot: agent, size: 46, animated: false)
                            }
                        }
                        if let groupRoutines { GroupEmptyRoleRows(store: groupRoutines) { choosingRole = $0 } }
                        ForEach(bots) { bot in
                            PageRow(title: bot.name, subtitle: "Your bot · runs on \(bot.providerTitle), outside this Mac",
                                    shorter: ["Your bot · on \(bot.providerTitle)"], trailing: .chevron, open: { opened = bot.botId }) {
                                RoomBotFace(provider: bot.provider, name: bot.name, size: 46)
                            }
                        }
                    }
                }
            }
            if !agents.isEmpty { PageFooter(answerRule) }
            if let groupRoutines {
                GroupRoutinesSection(store: groupRoutines, open: { openedRoutine = $0 }, add: { creatingRoutine = true })
            }
            if model.isOwner, let group { notifications(group) }
        }
        .actions { actions }
        .navigationDestination(item: $opened) { id in
            RoomMemberPage(roomName: group?.name ?? "Room", memberId: id, since: bots.first { $0.botId == id }.map(sinceLine), roles: groupRoutines,
                           remove: remove)
        }
        .navigationDestination(item: $openedRoutine) { id in
            if let group, let groupRoutines {
                GroupRoutinePage(store: groupRoutines, group: group, routineId: id, back: group.name)
            }
        }
    }

    /// The room's rule, said once: it changes when a person joins (an invite alone doesn't).
    private var answerRule: String {
        RoomPeopleStore.answerRule(roomPeople)
    }

    @ViewBuilder private func roomPicture(_ agents: [Bot]) -> some View {
        if let group, let tiles = model.groupTiles(group) {
            GroupPicture(tiles: tiles, size: 84)
        } else if agents.isEmpty {
            // A room with nobody in it has no picture to compose: its initial on a panel.
            Text(String((group?.name ?? "R").prefix(1)).uppercased()).font(.title2.weight(.semibold)).foregroundStyle(Palette.secondary)
                .frame(width: 64, height: 64).background(Palette.bubbleAgent, in: Circle())
        } else {
            GroupAvatar(members: agents, size: 64)
        }
    }

    private func countLine(agents: Int, bots: Int) -> String {
        let people = model.groupFaces(groupId).count
        return WhoIsIn.line(people: people > 0 ? people + 1 : 0, agents: agents, bots: bots)
    }

    @ViewBuilder private var actions: some View {
        if model.isOwner {
            // With the people list on, Add asks what to add first.
            PagePillPair(primary: .init("Add", systemImage: "plus") { if peopleOn { choosingAdd = true } else { adding = true } },
                         secondary: .init("Edit", systemImage: "pencil") { editing = true })
                .confirmationDialog("Add to \(group?.name ?? "the room")", isPresented: $choosingAdd) {
                    Button("Person") { addingPerson = PersonPreset() }
                    Button("Agent or bot") { adding = true }
                }
        } else {
            PagePill(title: "Edit", systemImage: "pencil") { editing = true }
        }
    }

    /// Where the room's agents work: one project for all of them, or each its own folder. The owner's alone.
    @ViewBuilder private var project: some View {
        if let folder = model.roomFolder(groupId) {
            PageGrid {
                PageRow(title: "Project", subtitle: folder.inherited ? RoomProjectText.none : folder.name, trailing: .chevron,
                        open: { pickingProject = true }) {
                    TileIcon(systemName: "arrow.triangle.branch").frame(width: 46, height: 46)
                }
            }
            .roomProjectPicking(groupId: groupId, isPresented: $pickingProject)
        }
    }

    /// The room's own notify switch, the same setting an agent's Advanced switch writes. Owner only: a member has a
    /// mute of their own (`MemberRoomInfoView`). With people in the room it covers their messages too.
    private func notifications(_ group: Bot) -> some View {
        PageGrid {
            let messages = group.unreadPeople != nil && !model.groupFaces(groupId).isEmpty
            SettingToggleRow("Notifications", subtitle: messages ? "New messages, answers and questions" : "When an agent here answers or needs you", icon: "bell",
                             isOn: Binding(get: { group.notify ?? true }, set: { model.setNotify(group, $0) }))
        }
    }

    @ViewBuilder private var people: some View {
        if let group, let roomPeople {
            RoomPeopleSection(group: group, store: roomPeople) { addingPerson = $0 ?? PersonPreset() }
        } else {
            PageSection("People") {
                PageGrid {
                    OwnerPageRow(room: groupId)
                }
            }
        }
    }

    /// What a bot sees, from when it joined: "What's said here since today 7:28 PM".
    private func sinceLine(_ bot: BotGuest) -> String {
        "What's said here since \(joined(bot) ?? "you added it")"
    }

    /// When the host wrote the join line: "today 11:02".
    private func joined(_ bot: BotGuest) -> String? {
        let line = model.allEntries(groupId).last { $0.data.notice == "botJoined" && ($0.data.text ?? "").hasPrefix(bot.name) }
        return line.map { RelativeTime.separator($0.date) }.map { $0.prefix(1).lowercased() + $0.dropFirst() }
    }

    /// The existing group edit does it. Returns whether the bot is out of the room.
    private func remove(_ botId: String) async -> Bool {
        guard let group else { return false }
        var draft = GroupDraft(group)
        draft.members.removeAll { $0 == botId }
        return (try? await model.updateGroup(draft)) != nil
    }
}

/// One agent or bot in a room, pushed from Room info (Back names the room). Only a bot someone brought in can be
/// removed here: the owner's own agents are changed in Edit.
private struct RoomMemberPage: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismiss) private var pop
    let roomName: String
    let memberId: String
    /// "What's said here since today 7:28 PM"; nil for the owner's own agent.
    let since: String?
    /// The owner's roles for the room: an agent's page lets the owner give or take its role.
    let roles: GroupRoutinesStore?
    let remove: (String) async -> Bool
    @State private var removing = false
    @State private var failed = false
    /// The last row seen, so the page still reads while the bot leaves the list.
    @State private var last: BotGuest?

    private var agent: Bot? { model.bots[memberId].flatMap { $0.botGuest == nil && !$0.isGroup ? $0 : nil } }
    private var bot: BotGuest? { model.botGuests.mine.first { $0.botId == memberId } ?? last }

    var body: some View {
        let guest = bot
        InnerPage(agent?.name ?? guest?.name ?? "Bot", back: roomName, thing: true) {
            if let agent {
                CharacterAvatar(bot: agent, size: 64, animated: false)
            } else if let guest {
                RoomBotFace(provider: guest.provider, name: guest.name, size: 64)
            }
        } context: {
            PageContextLine(agent != nil ? agent?.description ?? "" : "Your bot\(guest.map { " \u{00B7} on \($0.providerTitle)" } ?? "")")
        } content: {
            if let agent, let roles { GroupAgentRolesSection(store: roles, agent: agent, roomName: roomName) }
            if let guest {
                if let since {
                    PageGrid {
                        PageRow(title: "Sees", subtitle: since, shorter: ["Since " + since.dropFirst("What's said here since ".count)]) { TileIcon(systemName: "eye") }
                        PageRow(title: "Can't start agents", subtitle: "Only your messages do") { TileIcon(systemName: "bolt") }
                    }
                }
                if failed { PageErrorLine("Couldn't remove \(guest.name).", retry: { run(guest) }) }
                if model.isOwner {
                    PageEndButton("Remove \(guest.name)", role: .destructive,
                                  confirm: (title: "Remove \(guest.name) from \(roomName)?", message: "\(guest.name) stops seeing what is said there.", action: "Remove")) {
                        run(guest)
                    }
                    .disabled(removing)
                }
            }
        }
        .onAppear { last = model.botGuests.mine.first { $0.botId == memberId } }
    }

    private func run(_ guest: BotGuest) {
        // One call in flight: a second tap while it runs does nothing.
        guard !removing else { return }
        removing = true
        failed = false
        last = guest
        Task {
            let done = await remove(guest.botId)
            removing = false
            if done { pop() } else { failed = true }
        }
    }
}

/// Room info > Agents and bots > Add: the owner's agents, then their bots. A bot that can't join says why. Picking one
/// opens the card that says what it will see; its button is the yes.
struct AddToRoomSheet: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    let group: Bot
    @State private var pick: String?
    @State private var saving = false
    @State private var error: String?

    init(group: Bot, pick: String? = nil) {
        self.group = group
        _pick = State(initialValue: pick)
    }

    private var agents: [Bot] { model.roster.filter { !$0.isGroup && $0.botGuest == nil && !group.members.contains($0.id) } }
    private var bots: [BotGuest] { BotGuest.roomCandidates(model.botGuests.mine).filter { !group.members.contains($0.botId) } }
    private var pickedAgent: Bot? { agents.first { $0.id == pick } }
    private var pickedBot: BotGuest? { bots.first { $0.botId == pick && $0.roomBlock == nil } }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Add to \(group.name)") {}
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    if !agents.isEmpty { list("Your agents") { ForEach(agents) { agent in agentRow(agent) } } }
                    if !bots.isEmpty { list("Your bots") { ForEach(bots) { bot in botRow(bot) } } }
                    if agents.isEmpty && bots.isEmpty {
                        Text("Everyone you can add is already in this room.").kithText(.body).foregroundStyle(Palette.muted)
                    }
                    if let bot = pickedBot { botCard(bot) } else if let agent = pickedAgent { agentCard(agent) }
                    if let error { Text(error).kithText(.secondary).foregroundStyle(Palette.danger) }
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 24)
            }
        }
        .background(Palette.background)
        .animation(Motion.layout, value: pick)
    }

    private func list(_ title: String, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title.uppercased()).font(.system(size: 13, weight: .semibold)).tracking(0.8).foregroundStyle(Palette.muted).padding(.leading, 4)
            VStack(spacing: 0) { content() }
                .overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
        }
    }

    private func choice(face: some View, title: some View, detail: String?, selected: Bool, enabled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 14) {
                face.frame(width: 40, height: 40)
                VStack(alignment: .leading, spacing: 2) {
                    title.lineLimit(1)
                    if let detail { Text(detail).kithText(.secondary).fixedSize(horizontal: false, vertical: true) }
                }
                .foregroundStyle(enabled ? Palette.ink : Palette.muted)
                Spacer(minLength: 8)
                if enabled {
                    ZStack {
                        Circle().strokeBorder(Palette.border, lineWidth: 1.5).frame(width: 28, height: 28)
                        if selected {
                            Circle().fill(Palette.ink).frame(width: 28, height: 28)
                            Image(systemName: "checkmark").font(.system(size: 12, weight: .bold)).foregroundStyle(Palette.background)
                        }
                    }
                }
            }
            .padding(.horizontal, 14).padding(.vertical, 10)
            .frame(minHeight: 56)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func agentRow(_ agent: Bot) -> some View {
        choice(face: CharacterAvatar(bot: agent, size: 40, animated: false), title: Text(agent.name).kithText(.agentName),
               detail: nil, selected: pick == agent.id, enabled: true) { pick = pick == agent.id ? nil : agent.id }
    }

    private func botRow(_ bot: BotGuest) -> some View {
        let block = bot.roomBlock
        return choice(face: RoomBotFace(provider: bot.provider, name: bot.name, size: 40).opacity(block == nil ? 1 : 0.45),
                      title: HStack(spacing: 8) { Text(bot.name).kithText(.topBar); BotTag() },
                      detail: block ?? "Your bot · on \(bot.providerTitle)", selected: pick == bot.botId, enabled: block == nil) {
            pick = pick == bot.botId ? nil : bot.botId
        }
    }

    // MARK: the yes

    private func botCard(_ bot: BotGuest) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                RoomBotFace(provider: bot.provider, name: bot.name, size: 40)
                Text("\(bot.name) will see this room from now on.").kithText(.topBar).foregroundStyle(Palette.ink)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Text("It reads what is said here and answers on its turn or when someone @-mentions it. Its replies use the turns you give.")
                .kithText(.body).foregroundStyle(Palette.muted).fixedSize(horizontal: false, vertical: true)
            fact("arrow.up.right.square", "What it reads goes to \(bot.providerTitle), outside this Mac.")
            fact("bell", bot.isWoken ? "Woken on its turn through its webhook · \(bot.waitWords)." : "No wake is set: its turn counts as a pass unless it posts first.")
            buttons("Add \(bot.name)") { add(bot.botId) }
        }
        .cardSurface()
    }

    private func agentCard(_ agent: Bot) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("\(agent.name) joins this room.").kithText(.topBar).foregroundStyle(Palette.ink)
            Text("It answers on its turn or when someone @-mentions it.").kithText(.body).foregroundStyle(Palette.muted)
            buttons("Add \(agent.name)") { add(agent.id) }
        }
        .cardSurface()
    }

    private func fact(_ icon: String, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: icon).font(.system(size: 13)).foregroundStyle(Palette.muted).frame(width: 18)
            Text(text).kithText(.body).foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func buttons(_ title: String, add: @escaping () -> Void) -> some View {
        HStack(spacing: 10) {
            Button(action: add) {
                Group { if saving { Spinner(size: 14) } else { Text(title).font(.system(size: 17, weight: .semibold)) } }
                    .foregroundStyle(Palette.background).frame(maxWidth: .infinity, minHeight: 48)
                    .background(Palette.ink, in: Capsule())
            }
            .buttonStyle(.plain).disabled(saving)
            Button { pick = nil } label: {
                Text("Cancel").font(.system(size: 17, weight: .semibold)).foregroundStyle(Palette.ink)
                    .frame(maxWidth: .infinity, minHeight: 48)
                    .overlay(Capsule().strokeBorder(Palette.border, lineWidth: 1))
            }
            .buttonStyle(.plain).disabled(saving)
        }
        .padding(.top, 4)
    }

    /// The existing group edit does it: the room's members, plus this one (as `kith group add-bot` does).
    private func add(_ id: String) {
        guard !saving else { return }
        saving = true
        error = nil
        Task {
            do {
                var draft = GroupDraft(group)
                if !draft.members.contains(id) { draft.members.append(id) }
                try await model.updateGroup(draft)
                dismiss()
            } catch {
                withAnimation(Motion.fade) { self.error = error.localizedDescription }
            }
            saving = false
        }
    }
}

private extension View {
    func cardSurface() -> some View {
        padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.surface, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
            .transition(.opacity)
    }
}
