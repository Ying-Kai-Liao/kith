import KithKit
import SwiftUI

/// Creates or edits one routine of one agent: a Kith schedule. `job` nil is a new routine. Save and Remove go to the host
/// (`kithScheduleSave`, `kithSchedule` remove) and the agent's info read back replaces what the agent page shows.
struct RoutineEditorView: View {
    let botId: String
    let job: KithSchedule?
    /// The agent page's store: it takes the info the host read back. Nil from You > Routines, which reloads instead.
    var kith: KithInfoStore?
    /// After a save or a remove, so the caller can reload its list.
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var name = ""
    @State private var task = ""
    @State private var schedule = RoutineScheduleDraft()
    @State private var timeLimit = ""
    @State private var busy = false
    @State private var error: String?
    @State private var loaded = false
    @State private var preview: RoutineSchedulePreview?
    @State private var previewError: String?
    @State private var checkedSchedule: RoutineScheduleDraft?
    @State private var confirmRemove = false
    @State private var runs: [KithScheduleRun] = []
    /// The id a new routine is saved under: made once, so a second tap or a retry replaces rather than adds.
    @State private var newId: String?
    /// Any text field is being edited; cleared on save so nothing sits under the keyboard.
    @FocusState private var typing: Bool

    private static let kinds = [("cron", "Schedule"), ("interval", "Every"), ("once", "Once")]
    private static let styles = [("daily", "Daily"), ("weekdays", "Weekdays"), ("weekly", "Weekly"), ("custom", "Cron")]
    private static let units: [(id: Int64, label: String)] = [(60, "minutes"), (3600, "hours"), (86400, "days")]
    private static let weekdays = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"]

    private var trimmedTask: String { task.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var editable: Bool { job?.isEditable ?? true }

    private var timeout: Int? {
        let text = timeLimit.trimmingCharacters(in: .whitespaces)
        return text.isEmpty ? nil : Int(text)
    }

    private var timeoutValid: Bool {
        let text = timeLimit.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return true }
        guard let seconds = Int(text) else { return false }
        return (60...86_400).contains(seconds)
    }

    private var canSave: Bool {
        !trimmedTask.isEmpty && !model.isOffline && !busy && loaded && editable && timeoutValid &&
        checkedSchedule == schedule && previewError == nil
    }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(job == nil ? "New routine" : "Edit routine")
            CardForm { form }
                .disabled(busy)
            footer
        }
        .font(.system(size: 16))
        .foregroundStyle(Palette.text)
        .background(Palette.background)
        .kithDialog("Remove routine?", isPresented: $confirmRemove, message: "This stops its future runs. This can't be undone.") {
            [DialogAction("Remove routine", destructive: true) { remove() }]
        }
        .task { await start() }
        .task(id: schedule) {
            guard loaded else { return }
            do { try await Task.sleep(for: .milliseconds(300)) }
            catch { return }
            await checkSchedule()
        }
    }

    @ViewBuilder private var form: some View {
        CardSection("Routine") {
            Field("Name") {
                TextField("Name", text: $name, prompt: Text("Optional, e.g. Morning summary").foregroundStyle(Palette.secondary))
                    .routineInput().focused($typing)
            }
            Field("Task") {
                TextField("Task", text: $task, prompt: Text("What should the agent do each time it runs?").foregroundStyle(Palette.secondary), axis: .vertical)
                    .lineLimit(3...8).routineInput().focused($typing)
            }
        }
        CardSection("When") {
            if editable {
                ChoicePicker(selection: $schedule.kind, options: Self.kinds.map { (id: $0.0, label: $0.1) }, fitsAvailableWidth: true)
                if loaded { triggerFields } else { Label("Loading schedule…", systemImage: "clock").foregroundStyle(Palette.secondary) }
            } else {
                SheetNote(text: "This routine runs on a webhook. Webhook routines can't be edited here yet.")
            }
        }
        CardSection("Limit") {
            Field("Time limit (seconds)", detail: "Optional. A run is stopped after this long.") {
                TextField("Time limit", text: $timeLimit, prompt: Text("No limit").foregroundStyle(Palette.secondary))
                    .keyboardType(.numberPad).routineInput().focused($typing)
            }
            if !timeoutValid { SheetNote(text: "Enter a whole number of seconds from 60 to 86400", danger: true) }
        }
        if job != nil {
            if !runs.isEmpty {
                CardSection("Recent runs") {
                    ForEach(runs) { run in
                        HStack {
                            Text(run.date.map { $0.formatted(date: .abbreviated, time: .shortened) } ?? run.at)
                                .font(.system(size: 13.5))
                            Spacer(minLength: 8)
                            Text(run.word).font(.system(size: 13))
                                .foregroundStyle(run.failed ? Palette.danger : Palette.muted)
                        }
                    }
                }
            }
            CardSection {
                Button { confirmRemove = true } label: {
                    SheetRow(icon: "trash", title: "Remove routine")
                }
                .buttonStyle(.plain)
                .disabled(model.isOffline || busy)
            }
        }
    }

    @ViewBuilder private var triggerFields: some View {
        switch schedule.kind {
        case "interval": intervalFields
        case "once": onceFields
        default: cronFields
        }
    }

    private var cronFields: some View {
        VStack(alignment: .leading, spacing: 14) {
            ChoicePicker(selection: $schedule.calendarStyle, options: Self.styles.map { (id: $0.0, label: $0.1) }, fitsAvailableWidth: true)
            if schedule.calendarStyle == "custom" {
                Field("Cron") {
                    TextField("Cron", text: $schedule.expression, prompt: Text("0 9 * * 1-5").foregroundStyle(Palette.secondary))
                        .font(.body.monospaced()).autocorrectionDisabled().textInputAutocapitalization(.never)
                        .routineInput().focused($typing)
                }
            } else {
                if schedule.calendarStyle == "weekly" {
                    Field("Day") {
                        ChoicePicker(selection: $schedule.weekday, options: Self.weekdays.enumerated().map { (id: $0.offset, label: $0.element) },
                                     fitsAvailableWidth: true)
                    }
                }
                DatePicker("Time", selection: timeOfDay, displayedComponents: .hourAndMinute)
            }
            Field("Time zone") {
                TextField("Time zone", text: $schedule.zone, prompt: Text("Asia/Taipei").foregroundStyle(Palette.secondary))
                    .autocorrectionDisabled().textInputAutocapitalization(.never).routineInput().focused($typing)
            }
            schedulePreview
        }
    }

    private var intervalFields: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 10) {
                Text("Every")
                TextField("Amount", text: $schedule.amount).keyboardType(.numberPad).routineInput().focused($typing).frame(width: 90)
                ChoicePicker(selection: $schedule.unit, options: Self.units, fitsAvailableWidth: true)
            }
            schedulePreview
        }
    }

    private var onceFields: some View {
        VStack(alignment: .leading, spacing: 14) {
            DatePicker("Runs at", selection: $schedule.date)
            schedulePreview
        }
    }

    /// The draft keeps hour and minute as numbers; the picker wants a date.
    private var timeOfDay: Binding<Date> {
        Binding {
            Calendar.current.date(bySettingHour: schedule.hour, minute: schedule.minute, second: 0, of: .now) ?? .now
        } set: {
            let parts = Calendar.current.dateComponents([.hour, .minute], from: $0)
            schedule.hour = parts.hour ?? 0
            schedule.minute = parts.minute ?? 0
        }
    }

    /// One quiet line under the fields: what the host read, or why it can't.
    @ViewBuilder private var schedulePreview: some View {
        let preview = checkedSchedule == schedule ? preview : nil
        if let previewError {
            Text(previewError).font(.caption).foregroundStyle(Palette.danger)
                .fixedSize(horizontal: false, vertical: true)
        } else if let preview {
            VStack(alignment: .leading, spacing: 2) {
                Text(preview.summary).font(.caption.weight(.medium))
                if let next = preview.nextRunAt {
                    Text("Next \(Date(milliseconds: next).formatted(date: .abbreviated, time: .shortened))")
                        .font(.caption).foregroundStyle(Palette.secondary)
                }
                if let warning = preview.warning {
                    Text(warning).font(.caption).foregroundStyle(Palette.secondary)
                }
            }
        }
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 12) {
            if previewError != nil {
                Button("Check schedule again") { Task { await checkSchedule() } }
                    .buttonStyle(.plain).disabled(model.isOffline)
            }
            if let error {
                Label(error, systemImage: "exclamationmark.circle")
                    .font(.callout).foregroundStyle(Palette.danger).textSelection(.enabled)
            }
            if model.isOffline {
                Label("Connect to this computer to save your routine.", systemImage: "wifi.slash")
                    .font(.caption).foregroundStyle(Palette.danger)
            } else if loaded, trimmedTask.isEmpty {
                Text("Enter a task above to save.").font(.caption).foregroundStyle(Palette.secondary)
            }
            saveButton
        }
        .padding(20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.bottom, 16)
        .background(Palette.background)
    }

    private var saveButton: some View {
        Button(action: save) {
            HStack(spacing: 8) {
                if busy { Spinner() }
                Text(busy ? "Saving…" : job == nil ? "Create routine" : "Save changes")
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, minHeight: 26)
        }
        .buttonStyle(.primary)
        .disabled(!canSave)
        .keyboardShortcut("s", modifiers: .command)
    }

    // MARK: loading

    private func start() async {
        if let job {
            name = job.name ?? ""
            task = job.task
            timeLimit = job.timeout.map(String.init) ?? ""
        }
        await loadSchedule()
        await loadRuns()
    }

    /// The form's schedule: the host's reading of the job's trigger (so a daily cron shows as Daily), the app's own when
    /// the host can't be asked, a fresh daily one for a new routine.
    private func loadSchedule() async {
        defer { loaded = true }
        let zone = TimeZone.current.identifier
        guard let job, let triggers = Self.triggers(of: job, zone: zone) else {
            var fresh = RoutineScheduleDraft()
            fresh.calendarStyle = "daily"
            fresh.zone = zone
            schedule = fresh
            return
        }
        if let client = model.client, let result = try? await client.routineSchedule(triggers: triggers, timeZone: zone),
           ["cron", "interval", "once"].contains(result.draft.kind) {
            schedule = result.draft
            preview = result
            checkedSchedule = result.draft
        } else {
            schedule = Self.localDraft(triggers[0], zone: zone)
        }
    }

    /// The job's trigger as the editor's old trigger type; nil when it has none the editor can show.
    static func triggers(of job: KithSchedule, zone: String) -> [RoutineTrigger]? {
        if let trigger = job.trigger {
            let tz = trigger.tz.flatMap { $0 == "local" ? nil : $0 } ?? job.tz ?? zone
            switch trigger.type {
            case "cron": return trigger.expr.map { [RoutineTrigger(type: "cron", expression: $0, timeZone: tz)] }
            case "interval": return trigger.every.map { [RoutineTrigger(type: "interval", seconds: $0)] }
            case "once": return trigger.at.map { [RoutineTrigger(type: "once", at: Int64($0.date.timeIntervalSince1970 * 1000))] }
            default: return nil
            }
        }
        guard let cron = job.cron, !cron.isEmpty else { return nil }
        return [RoutineTrigger(type: "cron", expression: cron, timeZone: job.tz ?? zone)]
    }

    static func localDraft(_ trigger: RoutineTrigger, zone: String) -> RoutineScheduleDraft {
        var draft = RoutineScheduleDraft()
        draft.zone = trigger.timeZone ?? zone
        switch trigger.type {
        case "interval":
            draft.kind = "interval"
            let seconds = trigger.seconds ?? 3600
            let unit: Int64 = seconds % 86_400 == 0 ? 86_400 : seconds % 3_600 == 0 ? 3_600 : 60
            draft.unit = unit
            draft.amount = String(max(1, seconds / unit))
        case "once":
            draft.kind = "once"
            draft.at = trigger.at ?? 0
        default:
            draft.kind = "cron"
            draft.calendarStyle = "custom"
            draft.expression = trigger.expression ?? ""
        }
        return draft
    }

    private func loadRuns() async {
        guard let job else { return }
        #if DEBUG
        if DemoScreens.routines != nil {
            let now = Date.now
            runs = [KithScheduleRun(at: ISO8601DateFormatter().string(from: now.addingTimeInterval(-3_600)), state: "done"),
                    KithScheduleRun(at: ISO8601DateFormatter().string(from: now.addingTimeInterval(-90_000)), state: "failed")]
            return
        }
        #endif
        guard let client = model.client else { return }
        // An older host has no run log: the section just stays out.
        runs = (try? await client.kithScheduleRuns(botId: botId, id: job.id, limit: 5)) ?? []
    }

    private func checkSchedule() async {
        let requested = schedule
        preview = nil
        previewError = nil
        checkedSchedule = nil
        do {
            guard let client = model.client else { throw URLError(.notConnectedToInternet) }
            let result = try await client.routineSchedule(draft: requested)
            try Task.checkCancellation()
            guard schedule == requested else { return }
            preview = result
            checkedSchedule = requested
        } catch {
            guard !Task.isCancelled, schedule == requested else { return }
            previewError = error.localizedDescription
        }
    }

    // MARK: save and remove

    private func save() {
        guard let client = model.client, canSave else { return }
        typing = false
        busy = true
        error = nil
        let id = job?.id ?? newId ?? KithScheduleEdit.newId(name: name)
        if job == nil { newId = id }
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            defer { busy = false }
            do {
                let saved = try await client.kithScheduleSave(botId: botId, id: id, task: trimmedTask, draft: schedule,
                                                              name: trimmedName.isEmpty ? nil : trimmedName, timeout: timeout)
                try finish(saved.response)
            } catch { self.error = error.localizedDescription }
        }
    }

    private func remove() {
        guard let job, let client = model.client, !busy else { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try finish(try await client.kithSchedule(botId: botId, id: job.id, op: ScheduleOp.remove.rawValue))
            } catch { self.error = error.localizedDescription }
        }
    }

    /// Kith's answer: its info replaces the agent page's, or its own words say why not.
    private func finish(_ response: KithInfoResponse) throws {
        guard response.info != nil else { throw ScheduleError(message: response.error ?? "kith has no answer") }
        kith?.adopt(response)
        changed()
        dismiss()
    }
}

private extension View {
    func routineInput() -> some View {
        textFieldStyle(.plain)
            .padding(12)
            .background(Palette.bubbleUser, in: RoundedRectangle(cornerRadius: 12))
    }
}
