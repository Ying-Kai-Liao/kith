import KithKit
import SwiftUI

/// You > Routines (board "Routines v4"): every routine of the computer's agents, one section per agent with its face, each
/// row a time tile, a title and one line, and one thing at its end. A row opens the routine's page; "+" in the bar makes a
/// new one. Follow-ups come first. One call reads them all (`kithSchedules`); it runs on appearing, on pull to refresh, when
/// the app comes back to the front and after its own changes; nothing polls.
public struct RoutinesByAgentView: View {
    let store: BotStore
    /// The owned computers worth switching between, and what picking one does; none keeps the Mac's name as a plain line.
    var computers: [Computer] = []
    var pick: (ComputerID) -> Void = { _ in }
    @Environment(\.scenePhase) private var scenePhase
    @State private var listing = KithScheduleListing()
    @State private var loaded = false
    @State private var loading = false
    @State private var loadError: String?
    @State private var error: String?
    /// Routines whose Run again is in flight, as `botId/jobId`: the pill is off until the host answers.
    @State private var busy: Set<String> = []
    @State private var creating = false
    @State private var opened: RoutineRef?
    /// Every group's routines (the owner's), as the host lists them; empty while the host has no group routines yet.
    @State private var groupRoutines: [HostContract.RoomRoutine] = []
    @State private var openedGroup: GroupRoutineRef?

    public init(store: BotStore, computers: [Computer] = [], pick: @escaping (ComputerID) -> Void = { _ in }) {
        self.store = store
        self.computers = computers
        self.pick = pick
        #if DEBUG
        // The routine demo shots start with their page already open on the demo listing, so they don't wait on timers.
        if let demo = DemoScreens.routines, let what = DemoScreens.routineDemo {
            _listing = State(initialValue: demo)
            _loaded = State(initialValue: true)
            let id = what == "when" ? "morning-brief" : what
            if let job = demo.schedules.first(where: { $0.id == id }), let bot = job.botId {
                _opened = State(initialValue: RoutineRef(botId: bot, routineId: job.id))
            }
        }
        #endif
    }

    /// Agents (not rooms) by bot id.
    private var names: [String: String] {
        store.bots.values.filter { !$0.isGroup }.reduce(into: [:]) { $0[$1.id] = $1.name }
    }

    private var lookup: KithAgentLookup { KithAgentLookup(store.bots.values) }

    /// The computer's kith agents, by name (every agent when none says it is one); a built-in one keeps nothing, so no
    /// routine is made for it.
    private var agents: [Bot] {
        let all = store.bots.values.filter { !$0.isGroup && !$0.builtin }
        let kith = all.filter { $0.hqAgent != nil }
        return (kith.isEmpty ? all : kith).sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    public var body: some View {
        let groups = KithScheduleGroup.busiestFirst(KithScheduleGroup.group(listing, lookup: lookup))
        let followUps = KithFollowUps.group(jobs: listing.schedules, ended: listing.followUpsEnded)
        let plain = KithFollowUps.plain(listing.schedules)
        let canCreate = !store.isOffline && !agents.isEmpty
        ScrollViewReader { proxy in
        Group {
            let page = InnerPage("Routines", back: "You", create: canCreate ? (label: "New routine", action: { creating = true }) : nil) {
                TileIcon(systemName: "clock", size: 36)
            } context: {
                ComputerContextMenu(hostName: store.computer.name, computers: computers, pick: pick)
            } content: {
                if store.isOffline { PageEmptyLine("\(store.computer.name) is offline. Rows that need it are off until it's back.") }
                if let loadError { PageErrorState(loadError) { Task { await load(refresh: true) } } }
                FollowUpsSection(followUps: followUps, store: store) { _ in await load(refresh: true) }
                sections(groups, plain: plain)
                groupSections
                if let error { PageErrorLine(error) }
                if !plain.isEmpty { PageFooter("Each run posts in its agent’s chat.") }
            }
            if loaded, !plain.isEmpty || !followUps.coming.isEmpty {
                page.summary { summary(groups, plain: plain, followUps: followUps) }
            } else {
                page
            }
        }
        .refreshable { await load(refresh: true) }
        .navigationDestination(item: $opened) { ref in
            if let job = listing.schedules.first(where: { $0.botId == ref.botId && $0.id == ref.routineId }) {
                RoutinePage(botId: ref.botId, job: job, agentName: lookup.bot(id: ref.botId, agent: job.agent)?.name ?? job.agent ?? ref.botId, back: "Routines",
                            changed: { Task { await load(refresh: true) } })
                    .environment(store)
            }
        }
        .navigationDestination(item: $openedGroup) { ref in
            GroupRoutinePageHost(ref: ref, back: "Routines", changed: { Task { await load(refresh: true) } })
                .environment(store)
        }
        .kithSheet(isPresented: $creating) {
            NewRoutineSheet(agents: agents, changed: { Task { await load(refresh: true) } })
                .environment(store)
        }
        .foregroundStyle(Palette.text)
        .task(id: names.keys.sorted()) { await load() }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { Task { await load() } }
        }
        #if DEBUG
        .task(id: loaded) { await openDemo() }
        // The paused-tile shot: Ada's group is below the fold, so scroll the paused routine into view.
        .task(id: loaded) {
            guard loaded, DemoScreens.routineDemo == "paused-row" else { return }
            try? await Task.sleep(for: .milliseconds(800))
            proxy.scrollTo("weekly-review", anchor: .center)
        }
        #endif
        }
    }

    // MARK: sections

    @ViewBuilder private func sections(_ groups: [KithScheduleGroup], plain: [KithSchedule]) -> some View {
        if !loaded {
            PageSection("Routines") { PageSkeleton(rows: 3) }
        } else if plain.isEmpty, groupRoutines.isEmpty, groups.allSatisfy({ $0.error == nil }) {
            PageEmptyLine("No routines yet.", hint: "Ask an agent in its chat, or tap + to make one.")
        }
        ForEach(groups) { group in
            PageSection(group.title, picture: { face(group) }, accessory: {
                if !group.schedules.isEmpty { PageSectionCount(text: "\(group.schedules.count)") }
            }) {
                if !group.schedules.isEmpty {
                    PageGrid {
                        ForEach(group.schedules) { job in
                            KithRoutineRow(job: job, busy: busy.contains("\(group.id)/\(job.id)"), offline: store.isOffline,
                                           open: { opened = RoutineRef(botId: group.id, routineId: job.id) },
                                           runAgain: { runAgain(job, group.id) })
                                .id(job.id)
                        }
                    }
                }
                if group.error != nil { loadErrorLine() }
            }
        }
    }

    /// One section per group that has routines, as for an agent: the group's name and its routines. A group's routine is made
    /// in the group, so + above still makes an agent's.
    @ViewBuilder private var groupSections: some View {
        ForEach(groupRoutineRooms, id: \.room.id) { entry in
            let roles = GroupRoles(routines: entry.routines, rolesKnown: false)
            PageSection(entry.room.name, picture: { GroupAvatar(members: store.members(of: entry.room), size: 26) }, accessory: {
                PageSectionCount(text: "\(entry.routines.count)")
            }) {
                PageGrid {
                    ForEach(entry.routines, id: \.id) { routine in
                        GroupRoutineRow(routine: routine, roles: roles, open: { openedGroup = GroupRoutineRef(room: entry.room.id, routineId: routine.id) })
                    }
                }
            }
        }
    }

    /// The listed group routines by room, in the order the host gave them; a room this phone doesn't know has no section.
    private var groupRoutineRooms: [(room: Bot, routines: [HostContract.RoomRoutine])] {
        var order: [String] = []
        var byRoom: [String: [HostContract.RoomRoutine]] = [:]
        for routine in groupRoutines {
            if byRoom[routine.room] == nil { order.append(routine.room) }
            byRoom[routine.room, default: []].append(routine)
        }
        return order.compactMap { id in
            guard let room = store.bots[id], room.isGroup, let routines = byRoom[id] else { return nil }
            return (room, routines)
        }
    }

    /// The agent's avatar (found by bot id, then by `hqAgent`), else its initial on the panel colour: never a person glyph,
    /// which means a human here.
    @ViewBuilder private func face(_ group: KithScheduleGroup) -> some View {
        if let bot = lookup.bot(id: group.id, agent: group.agent) {
            BotAvatar(bot: bot, size: 26)
        } else {
            InitialFace(text: group.title, size: 26)
        }
    }

    /// "16 routines · 4 follow-ups · 1 failed", then "On 6 agents · next at 12:00".
    private func summary(_ groups: [KithScheduleGroup], plain: [KithSchedule], followUps: KithFollowUps) -> some View {
        let withRoutines = groups.filter { !$0.schedules.isEmpty }
        let failed = plain.filter { $0.lastRunFailed && !$0.paused }.count
        var parts: [String] = []
        if !plain.isEmpty { parts.append(plain.count == 1 ? "1 routine" : "\(plain.count) routines") }
        if !followUps.coming.isEmpty { parts.append(followUps.coming.count == 1 ? "1 follow-up" : "\(followUps.coming.count) follow-ups") }
        let primary = parts.joined(separator: " · ")
        var secondary = withRoutines.count == 1 ? "On 1 agent" : "On \(withRoutines.count) agents"
        if let next = plain.filter({ !$0.paused }).compactMap({ $0.nextRun?.date }).filter({ $0 > .now }).min() {
            secondary += " · next " + KithSchedule.nextWord(next)
        }
        return SummaryRow(primary: primary, warning: failed > 0 ? "\(failed) failed" : nil, secondary: plain.isEmpty ? nil : secondary, action: nil) {
            ForEach(withRoutines.prefix(3)) { group in
                face(group).overlay(Circle().strokeBorder(Palette.background, lineWidth: 2).padding(-1))
            }
        }
    }

    // MARK: acting

    /// The pill on a failed row: run it once more. Everything else about a routine is on its page.
    private func runAgain(_ job: KithSchedule, _ botId: String) {
        let key = "\(botId)/\(job.id)"
        guard !busy.contains(key), let client = store.client else { return }
        busy.insert(key)
        Task {
            defer { busy.remove(key) }
            do {
                let response = try await client.kithSchedule(botId: botId, id: job.id, op: ScheduleOp.run.rawValue)
                if response.info == nil { throw ScheduleError(message: response.error ?? "kith has no answer") }
                error = nil
            } catch {
                self.error = error.localizedDescription
            }
            await load(refresh: true)
        }
    }

    private func load(refresh: Bool = false) async {
        #if DEBUG
        if let demo = DemoScreens.routines {
            listing = demo
            loaded = true
            return
        }
        #endif
        // A pull to refresh while a load runs joins it rather than starting a second one.
        guard let client = store.client, !loading else { return }
        loading = true
        defer { loading = false }
        do {
            let result = try await client.kithSchedules(refresh: refresh)
            if Task.isCancelled { return }
            listing = result
            loadError = nil
        } catch is CancellationError {
            return
        } catch where KithScheduleListing.isUnknownMethod(error) {
            // A host before the method has no cross-agent list: nothing to show, and nothing to complain about.
            listing = KithScheduleListing()
            loadError = nil
        } catch {
            loadError = error.localizedDescription
        }
        await loadGroups()
        loaded = true
    }

    /// The groups' routines, for the owner. "Not available yet" (or a host that doesn't know the call) is no error: no group
    /// sections. Any other failure keeps what was shown.
    private func loadGroups() async {
        guard store.isOwner, let client = store.client else { return }
        do {
            groupRoutines = try await client.roomRoutines(room: nil)
        } catch {
            if GroupRoutines.isUnavailable(error) { groupRoutines = [] }
        }
    }

    #if DEBUG
    /// The routine screens' demo shots: `-kithRoutine <job id>` opens that routine's page, `new` the New routine sheet and
    /// `when` the Start when sheet over the first routine.
    private func openDemo() async {
        guard loaded, let what = DemoScreens.routineDemo else { return }
        // A cold first launch has shown the list again after the page opened (the stack rebuilt as bots came in), so
        // look again a few times and reopen what is closed.
        for _ in 0..<4 {
            try? await Task.sleep(for: .milliseconds(400))
            if Task.isCancelled { return }
            // No push animation: the shot is taken on a timer and must not catch the page half way in.
            var instant = Transaction(animation: nil)
            instant.disablesAnimations = true
            withTransaction(instant) {
                switch what {
                case "new": if !creating { creating = true }
                case "when": if opened == nil { opened = RoutineRef(botId: "ada", routineId: "morning-brief") }
                default:
                    if opened == nil, let job = listing.schedules.first(where: { $0.id == what }), let bot = job.botId {
                        opened = RoutineRef(botId: bot, routineId: job.id)
                    }
                }
            }
            try? await Task.sleep(for: .milliseconds(1100))
        }
    }
    #endif
}

private extension RoutinesByAgentView {
    /// Muted, not red: the faces and the one amber word are the only colour on the page (board R1/R3).
    func loadErrorLine() -> some View {
        HStack(spacing: 6) {
            Text("Couldn’t read the routines.").font(.footnote).foregroundStyle(Palette.secondary)
            Button("Try again") { Task { await load(refresh: true) } }
                .font(.footnote.weight(.semibold)).foregroundStyle(Palette.text).buttonStyle(PressScale())
        }
        .padding(.leading, 4)
    }
}
