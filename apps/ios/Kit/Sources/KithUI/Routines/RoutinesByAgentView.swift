import KithKit
import SwiftUI

/// You > Routines: every routine of the computer's agents, one section per agent, each with an on/off switch and Run
/// now; a row's title opens the editor, and New routine asks which agent first. One call reads them all (`kithSchedules`); it runs on appearing, on pull to refresh, when the app comes back
/// to the front and after its own changes; nothing polls.
public struct RoutinesByAgentView: View {
    let store: BotStore
    @Environment(\.scenePhase) private var scenePhase
    @State private var listing = KithScheduleListing()
    @State private var loaded = false
    @State private var loading = false
    @State private var loadError: String?
    @State private var error: String?
    /// Routines whose switch or Run now is in flight, as `botId/jobId`: their controls are off until the host answers.
    @State private var busy: Set<String> = []
    @State private var sheet: RoutineSheet?

    public init(store: BotStore) { self.store = store }

    /// Agents (not rooms) by bot id.
    private var names: [String: String] {
        store.bots.values.filter { !$0.isGroup }.reduce(into: [:]) { $0[$1.id] = $1.name }
    }

    /// The computer's kith agents, by name (every agent when none says it is one).
    private var agents: [Bot] {
        let all = store.bots.values.filter { !$0.isGroup }
        let kith = all.filter { $0.hqAgent != nil }
        return (kith.isEmpty ? all : kith).sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    public var body: some View {
        let groups = KithScheduleGroup.group(listing, names: names)
        CardForm {
            FollowUpsSection(followUps: KithFollowUps.group(jobs: listing.schedules, ended: listing.followUpsEnded), store: store) { _ in await load(refresh: true) }
            CardSection {
                Button { sheet = RoutineSheet(step: .pick) } label: {
                    SheetRow(icon: "plus", title: "New routine", accent: true)
                }
                .buttonStyle(.plain)
                .disabled(store.isOffline || agents.isEmpty)
            }
            if KithFollowUps.plain(listing.schedules).isEmpty {
                CardSection {
                    Text(loaded ? "No routines yet. Ask an agent in its chat for one." : "Loading routines…")
                        .foregroundStyle(Palette.secondary)
                }
            }
            ForEach(groups) { group in
                CardSection(group.title) {
                    ForEach(group.schedules) { job in row(job, in: group) }
                    if group.error != nil { SheetNote(text: "Couldn't read \(group.title)'s routines") }
                }
            }
            if let loadError { SheetNote(text: loadError, danger: true) { Task { await load(refresh: true) } } }
            if let error { SheetNote(text: error, danger: true) }
        }
        .foregroundStyle(Palette.text)
        .kithSheet(item: $sheet) { target in
            switch target.step {
            case .pick:
                RoutineAgentPicker(agents: agents) { sheet = RoutineSheet(step: .edit(botId: $0.id, job: nil)) }
            case let .edit(botId, job):
                RoutineEditorView(botId: botId, job: job, changed: { Task { await load(refresh: true) } })
                    .environment(store)
            }
        }
        .task(id: names.keys.sorted()) { await load() }
        .refreshable { await load(refresh: true) }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { Task { await load() } }
        }
    }

    private func row(_ job: KithSchedule, in group: KithScheduleGroup) -> some View {
        let key = "\(group.id)/\(job.id)"
        return KithRoutineRow(job: job, busy: busy.contains(key), offline: store.isOffline,
                              edit: { sheet = RoutineSheet(step: .edit(botId: group.id, job: job)) },
                              setPaused: { act(job, group.id, $0 ? .pause : .resume) }, runNow: { act(job, group.id, .run) })
    }

    private func act(_ job: KithSchedule, _ botId: String, _ op: ScheduleOp) {
        let key = "\(botId)/\(job.id)"
        guard !busy.contains(key), let client = store.client else { return }
        busy.insert(key)
        Task {
            defer { busy.remove(key) }
            do {
                let response = try await client.kithSchedule(botId: botId, id: job.id, op: op.rawValue)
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
        loaded = true
    }
}

/// What the sheet over You > Routines shows: the agent picker, then the editor for the pick (or for a row's routine).
private struct RoutineSheet: Identifiable {
    enum Step { case pick, edit(botId: String, job: KithSchedule?) }
    let id = UUID()
    var step: Step
}

/// New routine from You: which agent is it for.
private struct RoutineAgentPicker: View {
    let agents: [Bot]
    let pick: (Bot) -> Void

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Which agent?")
            CardForm {
                CardSection {
                    ForEach(agents) { bot in
                        Button { pick(bot) } label: { SheetRow(icon: "person", title: bot.name, chevron: true) }
                            .buttonStyle(.plain)
                    }
                }
            }
        }
        .background(Palette.background)
        .foregroundStyle(Palette.text)
    }
}
