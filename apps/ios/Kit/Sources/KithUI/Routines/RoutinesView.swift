import KithKit
import SwiftUI

/// An agent's routines: its Kith schedules, each with an on/off switch and Run now. Creating and editing happen in
/// chat for now ("Ask for a routine"); RoutineEditorView stays in the code for the host routines it belongs to.
struct RoutinesView: View {
    let botId: String
    /// A routine to open: nothing to open yet, the editor isn't offered on these rows.
    var initialId: String?
    /// Goes back to the chat once a request to the bot is in the composer.
    var leave: (() -> Void)?
    /// The agent's routines, and the store that reads and acts on them (its answer replaces `kithSchedules`).
    var kithSchedules: [KithSchedule] = []
    var kith: KithInfoStore?
    var schedulesUnreadable = false
    var botName = "the bot"
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Routines whose switch or Run now is in flight.
    @State private var busy: Set<String> = []
    @State private var error: String?

    var body: some View {
        CardSection("Routines") {
            if kithSchedules.isEmpty, !schedulesUnreadable {
                SheetNote(text: "No routines yet. Ask \(botName) for one.")
            }
            if schedulesUnreadable { SheetNote(text: "Couldn't read the routines") }
            ForEach(kithSchedules) { job in
                KithRoutineRow(job: job, busy: busy.contains(job.id), offline: model.isOffline || kith == nil,
                               setPaused: { act(job, $0 ? .pause : .resume) }, runNow: { act(job, .run) })
            }
            Button { ask("I want a routine that ") } label: {
                SheetRow(icon: "sparkles", title: "Ask \(botName) for a routine", accent: true)
            }
            .buttonStyle(.plain)
            .disabled(model.isOffline)
            if let error { SheetNote(text: error, danger: true) }
        }
        .foregroundStyle(Palette.text)
        .font(.system(size: 13))
    }

    private func ask(_ text: String) {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
            model.routineDrafts[botId] = text
            leave?()
        }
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
}
