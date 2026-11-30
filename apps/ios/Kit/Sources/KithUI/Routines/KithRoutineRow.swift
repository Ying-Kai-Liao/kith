import KithKit
import SwiftUI

/// One routine (a Kith schedule) in a list: its name, when it runs and how the last run went, an on/off switch, and
/// Run now once the row is open. The caller does the work and reloads; `busy` keeps both controls off meanwhile.
struct KithRoutineRow: View {
    let job: KithSchedule
    let busy: Bool
    let offline: Bool
    /// The row's title opens the editor.
    var edit: () -> Void = {}
    let setPaused: (Bool) -> Void
    let runNow: () -> Void
    @State private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                Button(action: edit) {
                    SheetRow(icon: "clock", title: job.title, detail: detail)
                }
                .buttonStyle(.plain)
                .disabled(offline)
                Button { withAnimation(Motion.layout) { open.toggle() } } label: {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Palette.muted.opacity(0.7))
                        .rotationEffect(.degrees(open ? 90 : 0))
                        .frame(width: 28, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(open ? "Hide details" : "Show details")
                Toggle(isOn: Binding(get: { !job.paused }, set: { setPaused(!$0) })) { EmptyView() }
                    .toggleStyle(.kith)
                    .fixedSize()
                    .accessibilityLabel(job.title)
                    .disabled(busy || offline)
            }
            if open {
                VStack(alignment: .leading, spacing: 8) {
                    if !job.task.isEmpty { Text(job.task).font(.system(size: 12.5)).foregroundStyle(Palette.secondary) }
                    Button(action: runNow) {
                        SheetRow(icon: "play.fill", title: job.isRunning ? "Running…" : "Run now", accent: true)
                    }
                    .buttonStyle(.plain)
                    .disabled(busy || offline || job.isRunning)
                }
                .padding(.leading, 29)
            }
        }
    }

    /// Cadence and next run, then how the last run went.
    private var detail: String {
        var first = job.plainCron
        if !job.paused, let next = job.nextRun, next.date > .now { first += " · next in \(RelativeTime.until(next.date))" }
        return first.isEmpty ? lastRun : first + "\n" + lastRun
    }

    private var lastRun: String {
        if job.isRunning { return "Running" }
        if job.paused { return job.lastRun.map { "Paused · last run \(kithAgo($0.date))" } ?? "Paused" }
        guard let last = job.lastRun else { return "Never run" }
        let result = job.lastStatus == "done" || job.lastStatus == nil ? "Done" : job.lastStatus!.capitalized
        return "\(result) \(kithAgo(last.date))"
    }
}
