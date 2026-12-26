import KithKit
import SwiftUI

/// Which group routine a list pushed: the room's bot id and the routine id.
struct GroupRoutineRef: Hashable, Identifiable {
    let room: String
    let routineId: String
    var id: String { room + "/" + routineId }
}

/// One group routine: the agent's routine page with Who on top. Run now and Pause, Who (the role and who has it now),
/// When, Do, and the last runs, each naming the agent that ran it since the role can change hands. Remove at the end.
/// The page looks the routine up again on every render, so a pause, a run or a hand-over read back shows without leaving.
struct GroupRoutinePage: View {
    let store: GroupRoutinesStore
    let group: Bot
    let routineId: String
    /// The previous page's name for Back.
    let back: String
    /// After a pause, a run or a remove, so the caller can read its own list again.
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(\.dismiss) private var pop
    @State private var busy = false
    @State private var error: String?
    @State private var runs: [HostContract.RoomRoutineRun] = []
    @State private var editing = false
    @State private var choosing: GroupRole?

    private var routine: HostContract.RoomRoutine? { store.routine(routineId) }
    private var offline: Bool { model.isOffline }
    private var controlsOff: Bool { busy || offline }

    var body: some View {
        Group {
            if let routine { page(routine) } else { Color.clear }
        }
        .task { await store.load() }
        .task(id: routine.map { "\($0.id)/\($0.lastRun?.at ?? 0)/\($0.lastRun?.state.rawValue ?? "")" }) { await loadRuns() }
        .refreshable {
            await store.load()
            await loadRuns()
        }
        .kithSheet(isPresented: $editing) {
            if let routine { GroupRoutineSheet(store: store, group: group, routine: routine, changed: changed).environment(model) }
        }
        .kithSheet(item: $choosing) { role in
            GroupRoleSheet(store: store, group: group, role: role, changed: changed).environment(model)
        }
    }

    @ViewBuilder private func page(_ routine: HostContract.RoomRoutine) -> some View {
        let roles = store.view
        let nobody = roles.holder(of: routine) == nil
        let shell = InnerPage(routine.name, back: back, thing: true) {
            GroupRoutineTile(routine: routine, size: 64)
        } context: {
            PageContextLine(contextLine(routine))
        } content: {
            if offline { PageEmptyLine("\(model.computer.name) is offline. Controls are off until it's back.") }
            whoSection(routine, roles)
            whenSection(routine, nobody: nobody)
            doSection(routine)
            historySection(routine, roles)
            if let error { PageErrorLine(error) }
            PageEndButton("Remove routine", role: .destructive,
                          confirm: (title: "Remove routine?", message: "This stops its future runs. This can't be undone.", action: "Remove routine")) {
                act(.remove)
            }
            .disabled(controlsOff)
        }
        .actions {
            PagePillPair(
                primary: .init(routine.lastRun?.state == .running ? "Running…" : "Run now", systemImage: "play.fill") { act(.run) },
                secondary: .init(routine.paused ? "Resume" : "Pause", systemImage: routine.paused ? "play" : "pause") { act(routine.paused ? .resume : .pause) },
                primaryFilled: !nobody
            )
            .opacity(controlsOff ? 0.5 : 1)
            .allowsHitTesting(!controlsOff)
        }
        if nobody {
            // Says what happened and fixes it in one tap: no other agent steps in.
            shell.alert {
                PageAlert(title: "Nobody is \(roles.name(of: routine.role))", detail: nobodyDetail(routine),
                          action: .init("Choose an agent") { choosing = role(routine, roles) })
            }
        } else if routine.lastRun?.state == .failed || routine.lastRun?.state == .interrupted {
            shell.alert {
                PageAlert(title: routine.lastRun?.state == .failed ? "Failed" : "Interrupted",
                          detail: routine.lastRun?.detail ?? "The last run didn't finish.", action: .init("Run again") { act(.run) })
            }
        } else {
            shell
        }
    }

    private func nobodyDetail(_ routine: HostContract.RoomRoutine) -> String {
        routine.lastRun?.state == .skipped ? "The last run was skipped. It runs again once an agent has the role." : "It runs once an agent has the role."
    }

    private func role(_ routine: HostContract.RoomRoutine, _ roles: GroupRoles) -> GroupRole {
        roles.choosable.first { $0.id == routine.role }
            ?? GroupRole(id: routine.role, name: roles.name(of: routine.role), holder: roles.holder(of: routine), reserved: false)
    }

    // MARK: sections

    private func contextLine(_ routine: HostContract.RoomRoutine) -> String {
        let cadence = routine.asSchedule?.cadence() ?? ""
        return cadence.isEmpty ? group.name : "\(group.name) · \(cadence)"
    }

    private func whoSection(_ routine: HostContract.RoomRoutine, _ roles: GroupRoles) -> some View {
        PageSection("Who") {
            PageGrid {
                PageRow(title: roles.name(of: routine.role), subtitle: roles.whoLine(role: routine.role) { model.bots[$0]?.name ?? $0 },
                        trailing: offline ? .none : .chevron, open: offline ? nil : { choosing = role(routine, roles) }) {
                    GroupRoleFace(holder: roles.holder(of: routine))
                }
            }
        }
    }

    private func whenSection(_ routine: HostContract.RoomRoutine, nobody: Bool) -> some View {
        let job = routine.asSchedule
        let title: String = {
            guard let job else { return "No schedule" }
            let text = job.tile() != nil ? job.plainCron : job.cadence()
            return text.isEmpty ? "No schedule" : text
        }()
        return PageSection("When") {
            PageGrid {
                PageRow(title: title, subtitle: whenSubtitle(routine, nobody: nobody), trailing: offline ? .none : .chevron,
                        open: offline ? nil : { editing = true }) {
                    GroupRoutineTile(routine: routine)
                }
            }
        }
    }

    private func whenSubtitle(_ routine: HostContract.RoomRoutine, nobody: Bool) -> String {
        var parts: [String] = []
        if let zone = routine.schedule.tz, zone != "local", let city = zone.split(separator: "/").last {
            parts.append(city.replacingOccurrences(of: "_", with: " ") + " time")
        }
        if routine.paused {
            parts.append("paused")
        } else if nobody {
            parts.append("waiting")
        } else if let next = routine.nextAt, Date(milliseconds: next) > .now {
            parts.append("next " + KithSchedule.nextWord(Date(milliseconds: next)))
        }
        let line = parts.joined(separator: " · ")
        return line.prefix(1).uppercased() + line.dropFirst()
    }

    private func doSection(_ routine: HostContract.RoomRoutine) -> some View {
        PageSection("Do", accessory: {
            Button("Edit") { editing = true }
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Palette.secondary)
                .buttonStyle(PressScale())
                .disabled(offline)
        }) {
            if !routine.task.isEmpty {
                Text(routine.task).font(.body).foregroundStyle(Palette.text)
                    .padding(.horizontal, 4)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    /// The latest runs, each naming its agent. An older host has no run log: the part stays out.
    @ViewBuilder private func historySection(_ routine: HostContract.RoomRoutine, _ roles: GroupRoles) -> some View {
        if !runs.isEmpty {
            PageSection("Last runs") {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(runs.prefix(8), id: \.id) { run in
                        GroupRunLine(run: run, agentName: run.agent.map { model.bots[$0]?.name ?? $0 }, role: roles.name(of: routine.role))
                    }
                }
            }
        }
    }

    // MARK: acting

    private func act(_ op: HostContract.RoomRoutineOp) {
        guard !busy, !offline else { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try await store.act(routineId, op: op)
                changed()
                if op == .remove { pop() } else if op == .run { await loadRuns() }
            } catch where error.isCancellation {
            } catch { self.error = error.localizedDescription }
        }
    }

    private func loadRuns() async {
        guard routine != nil else { return }
        if let found = try? await store.runs(routineId) { runs = found }
    }
}

/// One run: when it was, and the agent that did it with how it went, in one line. A run that didn't go well says why under it.
private struct GroupRunLine: View {
    let run: HostContract.RoomRoutineRun
    let agentName: String?
    let role: String

    var body: some View {
        let words = run.words(agentName: agentName, role: role)
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 10) {
                Text(when).font(.body).foregroundStyle(Palette.text).lineLimit(1)
                Spacer(minLength: 8)
                if run.state == .running { ThinkingOrb(size: 14, color: Palette.secondary) }
                Text(words.text).font(.subheadline).foregroundStyle(words.warning ? Palette.attention : Palette.secondary).lineLimit(1)
            }
            if run.state != .done, let detail = run.detail, !detail.isEmpty {
                Text(detail).font(.footnote).foregroundStyle(Palette.tertiary).fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 4)
        .padding(.vertical, 8)
        .frame(minHeight: 48, alignment: .leading)
    }

    private var when: String {
        let date = Date(milliseconds: run.at)
        let cal = Calendar.current
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = cal.timeZone
        if cal.isDateInToday(date) {
            f.dateFormat = "H:mm"
            return "Today, " + f.string(from: date)
        }
        f.dateFormat = "EEE d MMM"
        return f.string(from: date)
    }
}

/// A group routine opened from You > Routines: the page of a room it has no Room info for. It reads its room's roles and
/// routines itself.
struct GroupRoutinePageHost: View {
    let ref: GroupRoutineRef
    let back: String
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @State private var store: GroupRoutinesStore?

    var body: some View {
        Group {
            if let group = model.bots[ref.room], let store {
                GroupRoutinePage(store: store, group: group, routineId: ref.routineId, back: back, changed: changed)
            } else {
                Color.clear
            }
        }
        .task {
            guard store == nil else { return }
            let made = GroupRoutinesStore(room: ref.room) { [weak model] in model?.client }
            store = made
            await made.load()
        }
    }
}
