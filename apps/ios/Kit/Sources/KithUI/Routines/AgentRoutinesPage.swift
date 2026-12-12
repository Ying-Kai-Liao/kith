import KithKit
import SwiftUI

/// An agent page's Routines, pushed over the page inside its sheet: the same time-tile rows as You > Routines, then "Ask
/// <agent> for a routine". A row pushes the routine's page on this stack; "+" makes a new one for this agent.
struct AgentRoutinesPage: View {
    let botId: String
    let name: String
    /// A routine to open straight away (a card's link).
    var initialId: String?
    var kith: KithInfoStore?
    /// Closes the agent's sheet, for the ways out to its chat.
    let leave: () -> Void
    /// Back to the agent's page: this page is swapped in by state, not pushed.
    let goBack: () -> Void
    @Environment(BotStore.self) private var model
    @State private var opened: RoutineRef?
    @State private var creating = false

    private var schedules: [KithSchedule] { KithFollowUps.plain(kith?.info?.schedules ?? []) }
    private var canCreate: Bool { !model.isOffline && kith?.info != nil }

    var body: some View {
        InnerPage("Routines", back: name, create: canCreate ? (label: "New routine", action: { creating = true }) : nil) {
            TileIcon(systemName: "clock", size: 36)
        } context: {
            PageContextLine(name)
        } content: {
            if model.isOffline { PageEmptyLine("\(model.hostName) is offline. Rows that need it are off until it's back.") }
            if kith?.info != nil {
                RoutinesView(botId: botId, initialId: initialId, leave: leave, kithSchedules: schedules, kith: kith,
                             schedulesUnreadable: kith?.info?.errors["schedules"] != nil, botName: name,
                             open: { opened = RoutineRef(botId: botId, routineId: $0.id) }, titled: false)
            } else if kith?.isLoading ?? true {
                PageSkeleton(rows: 2)
            } else {
                PageEmptyLine("Routines show here once Kith answers.")
            }
        }
        .onBack(goBack)
        .navigationDestination(item: $opened) { ref in
            if let job = schedules.first(where: { $0.id == ref.routineId }) {
                RoutinePage(botId: botId, job: job, agentName: name, back: "Routines", kith: kith, leave: leave)
            }
        }
        .kithSheet(isPresented: $creating) {
            NewRoutineSheet(agents: model.bots[botId].map { [$0] } ?? [], fixedAgent: botId, kith: kith, leave: leave)
        }
    }
}
