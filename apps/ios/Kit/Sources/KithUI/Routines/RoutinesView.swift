import KithKit
import SwiftUI

/// An agent's routines: its Kith schedules as the same time-tile rows as You > Routines, and last "Ask <agent> for a routine".
/// A row opens the routine's page: pushed by the caller's stack (`open`), or, with none, in a sheet of its own. What a save,
/// a pause or a delete reads back comes back as the agent's info and replaces `kithSchedules`.
struct RoutinesView: View {
    let botId: String
    /// A routine to open (a card's link), once the list has it.
    var initialId: String?
    /// Goes back to the chat once a request to the bot is in the composer.
    var leave: (() -> Void)?
    /// The agent's routines, and the store that reads and acts on them (its answer replaces `kithSchedules`).
    var kithSchedules: [KithSchedule] = []
    var kith: KithInfoStore?
    var schedulesUnreadable = false
    var botName = "the bot"
    /// Opens a routine's page in the caller's stack; nil shows it in a sheet.
    var open: ((KithSchedule) -> Void)?
    /// A "Routines" section title with its "+": for a list that sits among other sections, not for a page of its own.
    var titled = true
    @Environment(BotStore.self) private var model
    @Environment(AccountStore.self) private var accounts: AccountStore?
    @Environment(\.dismissModal) private var dismissModal
    /// Routines whose Run again is in flight.
    @State private var busy: Set<String> = []
    @State private var error: String?
    @State private var shown: KithSchedule?
    @State private var creating = false
    @State private var openedInitial = false

    var body: some View {
        list
            .task(id: kithSchedules.map(\.id)) {
                guard !openedInitial, let initialId, let job = kithSchedules.first(where: { $0.id == initialId }) else { return }
                openedInitial = true
                show(job)
            }
    }

    @ViewBuilder private var list: some View {
        if titled {
            PageSection("Routines", accessory: {
                Button { creating = true } label: {
                    Image(systemName: "plus").font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.text)
                        .frame(width: 28, height: 28).contentShape(Rectangle())
                }
                .buttonStyle(PressScale())
                .accessibilityLabel("New routine")
                .disabled(model.isOffline || kith == nil)
            }) { rows }
            .modifier(sheets)
        } else {
            rows.modifier(sheets)
        }
    }

    private var rows: some View {
        VStack(alignment: .leading, spacing: 0) {
            if kithSchedules.isEmpty, !schedulesUnreadable { PageEmptyLine("No routines yet.").padding(.bottom, 8) }
            if schedulesUnreadable { PageErrorLine("Couldn't read the routines").padding(.bottom, 8) }
            PageGrid {
                ForEach(kithSchedules) { job in
                    KithRoutineRow(job: job, busy: busy.contains(job.id), offline: model.isOffline || kith == nil,
                                   open: { show(job) }, runAgain: { act(job, .run) })
                }
                PageRow(title: "Ask \(botName) for a routine", subtitle: "", trailing: .chevron, open: ask) {
                    TileIcon(systemName: "sparkles")
                }
                .disabled(model.isOffline)
            }
            if let error { PageErrorLine(error).padding(.top, 8) }
        }
    }

    private var sheets: RoutineSheets {
        RoutineSheets(page: $shown, creating: $creating, botId: botId, botName: botName, schedules: kithSchedules, kith: kith, leave: leave)
    }

    private func show(_ job: KithSchedule) {
        if let open { open(job) } else { shown = job }
    }

    private func ask() {
        RoutineChat.open(botId: botId, text: "I want a routine that ", model: model, accounts: accounts, dismiss: dismissModal, leave: leave)
    }

    private func act(_ job: KithSchedule, _ op: ScheduleOp) {
        guard let kith, !busy.contains(job.id) else { return }
        busy.insert(job.id)
        Task {
            defer { busy.remove(job.id) }
            do {
                try await kith.schedule(job.id, op: op)
                error = nil
            } catch { self.error = error.localizedDescription }
        }
    }

    /// The sheets of the list that is not in a stack of its own: one routine's page, and New routine.
    fileprivate struct RoutineSheets: ViewModifier {
        @Binding var page: KithSchedule?
        @Binding var creating: Bool
        let botId: String
        let botName: String
        let schedules: [KithSchedule]
        let kith: KithInfoStore?
        let leave: (() -> Void)?
        @Environment(BotStore.self) private var model

        func body(content: Content) -> some View {
            content
                .kithSheet(item: $page) { job in
                    NavigationStack {
                        RoutinePage(botId: botId, job: schedules.first { $0.id == job.id } ?? job, agentName: botName, back: "Routines",
                                    root: true, kith: kith, leave: leave)
                    }
                }
                .kithSheet(isPresented: $creating) {
                    NewRoutineSheet(agents: model.bots[botId].map { [$0] } ?? [], fixedAgent: botId, kith: kith, leave: leave)
                }
        }
    }
}
