import KithKit
import SwiftUI

/// A group routine's picture: its When as a time tile, like an agent's routine row.
struct GroupRoutineTile: View {
    let routine: HostContract.RoomRoutine
    var size: CGFloat = 46

    var body: some View {
        if let job = routine.asSchedule, job.tile() != nil {
            RoutineTile(job: job, size: size)
        } else {
            TileIcon(systemName: "clock", size: size)
        }
    }
}

/// One group routine in a list: the When as the picture, its name, and "Role · last run" (or "Nobody is Researcher").
struct GroupRoutineRow: View {
    let routine: HostContract.RoomRoutine
    let roles: GroupRoles
    let open: () -> Void

    var body: some View {
        let line = roles.rowLine(routine)
        PageRow(title: routine.name, subtitle: line.text, trailing: .chevron, warning: line.warning, warningColor: Palette.attention,
                dimmed: line.dimmed, open: open) {
            GroupRoutineTile(routine: routine)
        }
    }
}

/// A role's face: the agent that holds it, or a plain tile when nobody does.
struct GroupRoleFace: View {
    @Environment(BotStore.self) private var model
    let holder: String?
    var size: CGFloat = 46

    var body: some View {
        if let holder, let bot = model.bots[holder] {
            CharacterAvatar(bot: bot, size: size, animated: false)
        } else {
            TileIcon(systemName: "person.crop.circle.badge.questionmark", size: size)
        }
    }
}

// MARK: New and edit

/// New routine or Edit routine for a group: the agent's routine sheet with a Who row on top. Who is a role, not an agent:
/// the agent is shown ("lab has it now"), not chosen, and handing the role over moves the routine with it. A new role is
/// named here and given to an agent at the same Save. The last line says where it posts and who sees it.
struct GroupRoutineSheet: View {
    let store: GroupRoutinesStore
    let group: Bot
    /// The routine being changed; nil makes a new one.
    var routine: HostContract.RoomRoutine?
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var when = RoutineWhenModel()
    @State private var role: String
    @State private var makingRole: Bool
    @State private var newRoleName = ""
    @State private var newRoleAgent: String?
    @State private var task: String
    @State private var name: String
    @State private var busy = false
    @State private var error: String?
    /// The id a new routine is saved under: made once, so a second tap or a retry replaces rather than adds.
    @State private var newId: String?
    @FocusState private var typing: Bool

    init(store: GroupRoutinesStore, group: Bot, routine: HostContract.RoomRoutine? = nil, changed: @escaping () -> Void = {}) {
        self.store = store
        self.group = group
        self.routine = routine
        self.changed = changed
        _role = State(initialValue: routine?.role ?? store.view.choosable.first?.id ?? "")
        _makingRole = State(initialValue: routine == nil && store.view.choosable.isEmpty)
        _task = State(initialValue: routine?.task ?? "")
        _name = State(initialValue: routine?.name ?? "")
    }

    private var roles: GroupRoles { store.view }
    private var agents: [Bot] { model.members(of: group) }
    private var trimmedTask: String { task.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var newRoleId: String { GroupRoutines.roleId(newRoleName) }
    /// The name the new role would take is one a role already has: choosing that one above is what is meant.
    private var roleTaken: Bool { makingRole && roles.choosable.contains { $0.id == newRoleId } }
    private var whoReady: Bool { makingRole ? !newRoleId.isEmpty && newRoleAgent != nil && !roleTaken : !role.isEmpty }
    private var canSave: Bool { !trimmedTask.isEmpty && whoReady && when.ready && !model.isOffline && !busy }

    var body: some View {
        VStack(spacing: 0) {
            RoutineSheetHeader(title: routine == nil ? "New routine" : "Edit routine", canSave: canSave, saving: busy, save: save)
            PageScroll(top: 8) {
                who
                PageSection("When") { RoutineWhenFields(model: when) }
                PageSection("Do") {
                    VStack(alignment: .leading, spacing: 10) {
                        TextField("Task", text: $task, prompt: Text("What should the agent do each time it runs?").foregroundStyle(Palette.tertiary), axis: .vertical)
                            .lineLimit(3...8).groupRoutineBox().focused($typing)
                        TextField("Name", text: $name, prompt: Text("Name (optional)").foregroundStyle(Palette.tertiary))
                            .groupRoutineBox().focused($typing)
                    }
                }
                PageFooter(GroupRoutines.postsLine(room: group.name, people: model.roomPeopleNames(group.id),
                                                   firstRun: when.current?.nextRunAt.map { Date(milliseconds: $0).formatted(date: .abbreviated, time: .shortened) }))
                if model.isOffline { PageErrorLine("\(model.computer.name) is offline. Connect to save.") }
                if let error { PageErrorLine(error) }
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .foregroundStyle(Palette.text)
        .background(Palette.background)
        .task { await when.load(job: routine?.asSchedule, client: model.client) }
        .task(id: when.draft) {
            guard when.loaded else { return }
            do { try await Task.sleep(for: .milliseconds(300)) } catch { return }
            await when.check(client: model.client)
        }
    }

    // MARK: Who

    private var who: some View {
        PageSection("Who") {
            VStack(alignment: .leading, spacing: 10) {
                PageGrid {
                    ForEach(roles.choosable) { choice in
                        PageRow(title: choice.name, subtitle: roles.whoLine(role: choice.id, agentName: agentName),
                                trailing: !makingRole && choice.id == role ? .done(label: "Chosen") : .none,
                                open: { choose(choice.id) }) {
                            GroupRoleFace(holder: choice.holder)
                        }
                    }
                    PageRow(title: "New role", subtitle: "Name it, then choose an agent",
                            trailing: makingRole ? .done(label: "Chosen") : .none, open: { makingRole = true }) {
                        TileIcon(systemName: "plus")
                    }
                }
                if makingRole { newRole }
            }
        }
    }

    private var newRole: some View {
        VStack(alignment: .leading, spacing: 10) {
            TextField("Role", text: $newRoleName, prompt: Text("Name the role").foregroundStyle(Palette.tertiary))
                .groupRoutineBox().focused($typing)
            if roleTaken { PageErrorLine("There is already a role by that name. Choose it above.") }
            if agents.isEmpty {
                PageEmptyLine("No agents in this room yet.", hint: "Add one from Room info first.")
            } else {
                GroupAgentChips(agents: agents, selection: $newRoleAgent)
            }
        }
    }

    private func choose(_ id: String) {
        role = id
        makingRole = false
    }

    private func agentName(_ id: String) -> String { model.bots[id]?.name ?? id }

    // MARK: Save

    private func save() {
        guard canSave else { return }
        typing = false
        busy = true
        error = nil
        let id = routine?.id ?? newId ?? KithScheduleEdit.newId(name: trimmedName.isEmpty ? String(trimmedTask.prefix(40)) : trimmedName)
        if routine == nil { newId = id }
        let title = trimmedName.isEmpty ? Self.title(from: trimmedTask) : trimmedName
        Task {
            defer { busy = false }
            do {
                // A new role first: once it is made the sheet picks it, so a retry after a failed save doesn't hand it over again.
                if makingRole, let agent = newRoleAgent {
                    let made = newRoleName.trimmingCharacters(in: .whitespacesAndNewlines)
                    try await store.setRole(made, agent: agent)
                    role = GroupRoutines.roleId(made)
                    makingRole = false
                }
                try await store.save(id: id, role: role, name: title, task: trimmedTask, schedule: when.draft)
                changed()
                dismiss()
            } catch where error.isCancellation {
            } catch { self.error = error.localizedDescription }
        }
    }

    /// A routine with no name is called by the start of its task: the host keeps a name for every routine.
    static func title(from task: String) -> String {
        let line = task.split(whereSeparator: \.isNewline).first.map(String.init) ?? task
        guard line.count > 40 else { return line }
        let cut = String(line.prefix(40))
        return (cut.lastIndex(of: " ").map { String(cut[..<$0]) } ?? cut)
    }
}

private extension View {
    func groupRoutineBox() -> some View {
        textFieldStyle(.plain)
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

/// The room's agents as faces to pick one from, as the agent routine sheet's Who picker does.
struct GroupAgentChips: View {
    let agents: [Bot]
    @Binding var selection: String?

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(agents) { bot in
                    let on = bot.id == selection
                    Button { selection = bot.id } label: {
                        VStack(spacing: 6) {
                            BotAvatar(bot: bot, size: 52)
                                .overlay(alignment: .bottomTrailing) {
                                    if on {
                                        Image(systemName: "checkmark").font(.system(size: 10, weight: .bold)).foregroundStyle(Palette.background)
                                            .frame(width: 20, height: 20).background(Palette.text, in: Circle())
                                            .overlay(Circle().strokeBorder(Palette.background, lineWidth: 2))
                                            .offset(x: 4, y: 4)
                                    }
                                }
                            Text(bot.name).font(.footnote.weight(on ? .semibold : .regular)).foregroundStyle(on ? Palette.text : Palette.secondary)
                                .lineLimit(1)
                        }
                        .frame(width: 76)
                        .padding(.vertical, 8)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(PressScale())
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
            .padding(.horizontal, 4)
        }
    }
}

// MARK: Role

/// Who has a role: the room's agents, one tap hands it over (and closes). From a routine's Who row, or Choose on an empty
/// role. Remove takes the role back from whoever holds it; Lead is handed over but not removed here.
struct GroupRoleSheet: View {
    let store: GroupRoutinesStore
    let group: Bot
    let role: GroupRole
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var busy = false
    @State private var error: String?

    private var agents: [Bot] { model.members(of: group) }
    /// The role as the store has it now (a hand-over elsewhere moves it).
    private var holder: String? { store.view.holder(of: role.id) }

    var body: some View {
        VStack(spacing: 0) {
            RoutineSheetHeader(title: role.name, saveTitle: "Done", canSave: true, save: { dismiss() })
            PageScroll(top: 8) {
                PageSection("Who has it") {
                    if agents.isEmpty {
                        PageEmptyLine("No agents in this room yet.")
                    } else {
                        PageGrid {
                            ForEach(agents) { agent in
                                PageRow(title: agent.name, subtitle: agent.description, trailing: agent.id == holder ? .done(label: "Has it") : .none,
                                        open: { give(agent.id) }) {
                                    CharacterAvatar(bot: agent, size: 46, animated: false)
                                }
                            }
                        }
                    }
                }
                PageFooter("One agent at a time. An agent can have more than one role.")
                if let error { PageErrorLine(error) }
                if holder != nil, !role.reserved {
                    PageEndButton("Remove role", role: .destructive,
                                  confirm: (title: "Remove \(role.name)?", message: "No agent has it after this. Its routines wait until one does.", action: "Remove role")) {
                        take()
                    }
                    .disabled(busy || model.isOffline)
                }
            }
        }
        .foregroundStyle(Palette.text)
        .background(Palette.background)
    }

    private func give(_ agent: String) {
        guard !busy, !model.isOffline, agent != holder else { return }
        run { try await store.setRole(role.name, agent: agent) }
    }

    private func take() {
        guard !busy else { return }
        run { try await store.setRole(role.name, agent: nil) }
    }

    private func run(_ work: @escaping () async throws -> Void) {
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try await work()
                changed()
                dismiss()
            } catch where error.isCancellation {
            } catch { self.error = error.localizedDescription }
        }
    }
}

/// Name a role and give it to one agent: from that agent's page in the group.
struct GroupNewRoleSheet: View {
    let store: GroupRoutinesStore
    let agent: Bot
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var name = ""
    @State private var busy = false
    @State private var error: String?

    private var taken: Bool { store.view.choosable.contains { $0.id == GroupRoutines.roleId(name) } }
    private var canSave: Bool { !GroupRoutines.roleId(name).isEmpty && !taken && !busy && !model.isOffline }

    var body: some View {
        VStack(spacing: 0) {
            RoutineSheetHeader(title: "New role", canSave: canSave, saving: busy, save: save)
            PageScroll(top: 8) {
                PageSection("Name") {
                    TextField("Role", text: $name, prompt: Text("Researcher").foregroundStyle(Palette.tertiary))
                        .textFieldStyle(.plain)
                        .padding(14)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                }
                if taken { PageErrorLine("There is already a role by that name.") }
                PageFooter("\(agent.name) has it from now on.")
                if let error { PageErrorLine(error) }
            }
        }
        .foregroundStyle(Palette.text)
        .background(Palette.background)
    }

    private func save() {
        guard canSave else { return }
        busy = true
        error = nil
        let made = name.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            defer { busy = false }
            do {
                try await store.setRole(made, agent: agent.id)
                changed()
                dismiss()
            } catch where error.isCancellation {
            } catch { self.error = error.localizedDescription }
        }
    }
}
