import KithKit
import SwiftUI

/// An agent's routines: its Kith schedules, each with an on/off switch and Run now. The + and a row's title open the
/// editor; what it saves comes back as the agent's info and replaces `kithSchedules`.
struct RoutinesView: View {
    let botId: String
    /// A routine to open (a card's link): not used yet, rows open their own editor.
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
    @State private var editing: RoutineEdit?

    var body: some View {
        CardSection("Routines", content: {
            if kithSchedules.isEmpty, !schedulesUnreadable {
                SheetNote(text: "No routines yet. Ask \(botName) for one.")
            }
            if schedulesUnreadable { SheetNote(text: "Couldn't read the routines") }
            ForEach(kithSchedules) { job in
                KithRoutineRow(job: job, busy: busy.contains(job.id), offline: model.isOffline || kith == nil,
                               edit: { editing = RoutineEdit(job: job) },
                               setPaused: { act(job, $0 ? .pause : .resume) }, runNow: { act(job, .run) })
            }
            Button { ask("I want a routine that ") } label: {
                SheetRow(icon: "sparkles", title: "Ask \(botName) for a routine", accent: true)
            }
            .buttonStyle(.plain)
            .disabled(model.isOffline)
            if let error { SheetNote(text: error, danger: true) }
        }, accessory: {
            Button { editing = RoutineEdit(job: nil) } label: {
                Image(systemName: "plus").font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.accent)
                    .frame(width: 28, height: 28).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("New routine")
            .disabled(model.isOffline || kith == nil)
        })
        .foregroundStyle(Palette.text)
        .font(.system(size: 13))
        .kithSheet(item: $editing) { target in
            RoutineEditorView(botId: botId, job: target.job, kith: kith)
        }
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

/// One open editor: a routine to edit, or nil for a new one.
struct RoutineEdit: Identifiable {
    let id = UUID()
    var job: KithSchedule?
}
