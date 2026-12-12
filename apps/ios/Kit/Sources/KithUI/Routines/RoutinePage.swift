import KithKit
import SwiftUI

/// Which routine a list pushed: the agent's bot id and the job id. The page looks the job up again on every render, so a
/// pause or a run read back from the host shows without leaving.
struct RoutineRef: Hashable, Identifiable {
    let botId: String
    let routineId: String
    var id: String { botId + "/" + routineId }
}

/// One routine (Routines board v4): its When as the picture, Run now and Pause, When, Do, the last 14 days and the latest
/// runs, and Delete at the end. The page a row of You > Routines or an agent's Routines pushes; from a sheet's own list it
/// is that sheet's first page (`root`). A failed last run puts what went wrong first.
struct RoutinePage: View {
    let botId: String
    let job: KithSchedule
    let agentName: String
    /// The previous page's name for Back.
    let back: String
    var root = false
    /// The agent page's store: it takes the info the host reads back.
    var kith: KithInfoStore?
    /// Closes the agent's sheet when the person leaves for its chat from its page.
    var leave: (() -> Void)?
    /// After a pause, a run or a delete, so the caller can read its list again.
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(AccountStore.self) private var accounts: AccountStore?
    @Environment(\.dismiss) private var pop
    @Environment(\.dismissModal) private var dismissModal
    @State private var busy = false
    @State private var error: String?
    @State private var runs: [KithScheduleRun] = []
    @State private var editing: RoutineEditTarget?

    private var offline: Bool { model.isOffline }
    private var controlsOff: Bool { busy || offline }

    var body: some View {
        shell
            .refreshable { await loadRuns() }
            #if DEBUG
            // The scrolled shots (`-kithRoutineScroll end`) start at the foot: the run rows, footer and Delete routine.
            .defaultScrollAnchor(UserDefaults.standard.string(forKey: "kithRoutineScroll") == "end" ? UnitPoint.bottom : UnitPoint.top)
            #endif
            .task(id: "\(job.id)/\(job.lastRun?.date.timeIntervalSince1970 ?? 0)") { await loadRuns() }
            #if DEBUG
            // The Start when shot (`-kithRoutine when`) opens the sheet over the routine's page.
            .task {
                guard DemoScreens.routineDemo == "when" else { return }
                try? await Task.sleep(for: .milliseconds(400))
                editing = RoutineEditTarget(kind: .when)
            }
            #endif
            .kithSheet(item: $editing) { target in
                switch target.kind {
                case .when: StartWhenSheet(botId: botId, job: job, kith: kith, changed: changed)
                case .task: EditRoutineSheet(botId: botId, job: job, kith: kith, changed: changed)
                }
            }
    }

    @ViewBuilder private var shell: some View {
        let page = InnerPage(job.title, root: root, back: back, thing: true) {
            RoutineTile(job: job, size: 64)
        } context: {
            HStack(spacing: 6) {
                face
                Text(contextLine).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
            }
        } content: {
            if offline { PageEmptyLine("\(model.computer.name) is offline. Controls are off until it's back.") }
            whenSection
            doSection
            if job.tile() == nil, job.trigger?.type == "webhook" { RoutineWebhookPanel(botId: botId, routineId: job.id) }
            historySection
            if let error { PageErrorLine(error) }
            PageEndButton("Delete routine", role: .destructive,
                          confirm: (title: "Delete routine?", message: "This stops its future runs. This can't be undone.", action: "Delete routine")) {
                act(.remove)
            }
            .disabled(controlsOff)
        }
        .actions {
            PagePillPair(
                primary: .init(runLabel, systemImage: "play.fill") { act(.run) },
                secondary: .init(job.paused ? "Resume" : "Pause", systemImage: job.paused ? "play" : "pause") { act(job.paused ? .resume : .pause) },
                // The alert's "Ask" is the one filled button; running again doesn't fix what failed.
                primaryFilled: !(job.lastRunFailed && !job.isRunning)
            )
            .opacity(controlsOff ? 0.5 : 1)
            .allowsHitTesting(!controlsOff)
        }
        if job.lastRunFailed, !job.isRunning {
            page.alert {
                PageAlert(title: failedTitle, detail: failureDetail, action: .init("Ask \(agentName)") { askAboutFailure() })
            }
        } else {
            page
        }
    }

    // MARK: header

    @ViewBuilder private var face: some View {
        if let bot = model.bots[botId] { BotAvatar(bot: bot, size: 20) }
    }

    private var contextLine: String {
        let cadence = job.cadence()
        return cadence.isEmpty ? agentName : "\(agentName) · \(cadence)"
    }

    private var runLabel: String {
        if job.isRunning { return "Running…" }
        return job.lastRunFailed ? "Run again" : "Run now"
    }

    private var failedTitle: String {
        job.lastRun.map { "Failed " + KithSchedule.ago($0.date) } ?? "Failed"
    }

    /// The host's reason for the latest failed run when its log has one; else only what is known.
    private var failureDetail: String {
        if let why = runs.first(where: { $0.failed })?.why, !why.isEmpty { return why }
        return "The last run didn't finish."
    }

    // MARK: sections

    private var whenSection: some View {
        PageSection("When") {
            PageGrid {
                let editable = job.isEditable && !offline
                PageRow(title: whenTitle, subtitle: whenSubtitle, trailing: editable ? .chevron : .none,
                        open: editable ? { editing = RoutineEditTarget(kind: .when) } : nil) {
                    RoutineTile(job: job)
                }
            }
        }
    }

    private var whenTitle: String {
        let title = job.tile() != nil ? job.plainCron : job.cadence()
        return title.isEmpty ? "No schedule" : title
    }

    private var whenSubtitle: String {
        if job.trigger?.type == "webhook" { return "Any app can start it" }
        var parts: [String] = []
        if let zone = job.tz ?? job.trigger?.tz, zone != "local", let city = zone.split(separator: "/").last {
            parts.append(city.replacingOccurrences(of: "_", with: " ") + " time")
        }
        if job.paused {
            parts.append("paused")
        } else if let next = job.nextRun, next.date > .now {
            parts.append("next " + KithSchedule.nextWord(next.date))
        }
        let line = parts.joined(separator: " · ")
        return line.prefix(1).uppercased() + line.dropFirst()
    }

    private var doSection: some View {
        PageSection("Do", accessory: {
            if job.isEditable {
                Button("Edit") { editing = RoutineEditTarget(kind: .task) }
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
                    .buttonStyle(PressScale())
                    .disabled(offline)
            }
        }) {
            VStack(alignment: .leading, spacing: 10) {
                if !job.task.isEmpty {
                    Text(job.task).font(.body).foregroundStyle(Palette.text)
                        .padding(.horizontal, 4)
                        .fixedSize(horizontal: false, vertical: true)
                }
                PageRow(title: "Time limit", subtitle: "", trailing: .text(limitText)) { TileIcon(systemName: "timer") }
            }
        }
    }

    private var limitText: String {
        guard let seconds = job.timeout else { return "None" }
        if seconds % 3600 == 0 { return "\(seconds / 3600) h" }
        if seconds % 60 == 0 { return "\(seconds / 60) min" }
        return "\(seconds) s"
    }

    /// The row of dots and the latest runs. An older host has no run log: the part stays out.
    @ViewBuilder private var historySection: some View {
        if !runs.isEmpty {
            let days = RunDay.fortnight(runs)
            PageSection("Last 14 days", accessory: { PageSectionCount(text: tally(days)) }) {
                VStack(alignment: .leading, spacing: 0) {
                    RunDots(days: days)
                    ForEach(runs.prefix(5)) { RunLine(run: $0, limit: job.timeout) }
                }
            }
        }
    }

    private func tally(_ days: [RunDay]) -> String {
        let done = days.filter { $0 == .done }.count
        let failed = days.filter { $0 == .failed }.count
        return failed > 0 ? "\(done) done · \(failed) failed" : "\(done) done"
    }

    // MARK: acting

    private func act(_ op: ScheduleOp) {
        guard !busy, !offline, let client = model.client else { return }
        if op == .run, job.isRunning { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                let response = try await client.kithSchedule(botId: botId, id: job.id, op: op.rawValue)
                try routineFinish(response, kith: kith, changed: changed)
                if op == .remove {
                    if root { dismissModal() } else { pop() }
                } else if op == .run {
                    await loadRuns()
                }
            } catch { self.error = error.localizedDescription }
        }
    }

    /// Puts the failure in the agent's box and opens its chat: a missing drive isn't fixed by running again.
    private func askAboutFailure() {
        RoutineChat.open(botId: botId, text: "\"\(job.title)\" failed. What went wrong?", model: model, accounts: accounts,
                         dismiss: dismissModal, leave: leave)
    }

    private func loadRuns() async {
        #if DEBUG
        if DemoScreens.routines != nil { runs = DemoScreens.routineRuns(for: job); return }
        #endif
        guard let client = model.client else { return }
        runs = (try? await client.kithScheduleRuns(botId: botId, id: job.id, limit: 60)) ?? runs
    }
}

/// An open edit sheet of one routine: its When or its Do.
struct RoutineEditTarget: Identifiable {
    enum Kind { case when, task }
    let id = UUID()
    let kind: Kind
}

/// 14 bars, oldest first: ink for a day it ran, attention for a day it failed, the line colour for a quiet one.
private struct RunDots: View {
    let days: [RunDay]

    var body: some View {
        VStack(spacing: 6) {
            HStack(spacing: 5) {
                ForEach(Array(days.enumerated()), id: \.offset) { _, day in
                    RoundedRectangle(cornerRadius: 6, style: .continuous).fill(color(day)).frame(height: 22)
                }
            }
            HStack {
                Text("14 days ago")
                Spacer()
                Text("Today")
            }
            .font(.caption)
            .foregroundStyle(Palette.tertiary)
        }
        .padding(.horizontal, 4)
        .padding(.bottom, 6)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Last 14 days: \(days.filter { $0 == .done }.count) days it ran, \(days.filter { $0 == .failed }.count) days it failed")
    }

    private func color(_ day: RunDay) -> Color {
        switch day {
        case .done: Palette.text.opacity(0.85)
        case .failed: Palette.attention
        case .quiet: Palette.line
        }
    }
}

/// One run: when it was and how it went, in one line.
private struct RunLine: View {
    let run: KithScheduleRun
    let limit: Int?

    var body: some View {
        HStack(spacing: 10) {
            Text(when).font(.body).foregroundStyle(Palette.text).lineLimit(1)
            Spacer(minLength: 8)
            // Running has no counter: the orb and the word.
            if run.word == "Running" { ThinkingOrb(size: 14, color: Palette.secondary) }
            Text(result).font(.subheadline).foregroundStyle(run.failed || run.timedOut ? Palette.attention : Palette.secondary).lineLimit(1)
        }
        .padding(.horizontal, 4)
        .frame(minHeight: 48)
    }

    private var result: String {
        run.resultText(limit: limit)
    }

    private var when: String {
        guard let date = run.date else { return run.at }
        let cal = Calendar.current
        // Fixed 24-hour like the tiles, whatever the device's clock setting.
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = cal.timeZone
        f.dateFormat = "H:mm"
        let time = f.string(from: date)
        if cal.isDateInToday(date) { return "Today, " + time }
        if cal.isDateInYesterday(date) { return "Yesterday, " + time }
        f.dateFormat = "EEE d MMM"
        return f.string(from: date) + ", " + time
    }
}
