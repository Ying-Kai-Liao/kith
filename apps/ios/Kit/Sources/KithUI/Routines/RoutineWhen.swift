import KithKit
import Observation
import SwiftUI

/// The When of one routine while it is being made or changed: the form's draft, and the host's reading of it (a summary
/// and the next run). The host does all the scheduling; this only holds what the person picked.
@MainActor @Observable
final class RoutineWhenModel {
    var draft = RoutineScheduleDraft()
    private(set) var preview: RoutineSchedulePreview?
    private(set) var previewError: String?
    private var checked: RoutineScheduleDraft?
    private(set) var loaded = false

    /// The draft was read by the host as it stands, and the host liked it.
    var ready: Bool { loaded && checked == draft && previewError == nil }

    /// What the host said about the draft as it stands now; nil while it is being read again.
    var current: RoutineSchedulePreview? { checked == draft ? preview : nil }

    /// The form's schedule: the host's reading of the job's trigger (so a daily cron shows as Every day), the app's own when
    /// the host can't be asked, a fresh daily one for a new routine. A schedule the form can't express shows as it is and
    /// is not rewritten until the person saves.
    func load(job: KithSchedule?, client: HostClient?) async {
        defer { loaded = true }
        let zone = TimeZone.current.identifier
        guard let job, let triggers = Self.triggers(of: job, zone: zone) else {
            var fresh = RoutineScheduleDraft()
            fresh.calendarStyle = "daily"
            fresh.zone = zone
            draft = fresh
            return
        }
        if let client, let result = try? await client.routineSchedule(triggers: triggers, timeZone: zone),
           ["cron", "interval", "once"].contains(result.draft.kind) {
            draft = result.draft
            preview = result
            checked = result.draft
        } else {
            draft = Self.localDraft(triggers[0], zone: zone)
        }
    }

    func check(client: HostClient?) async {
        let requested = draft
        preview = nil
        previewError = nil
        checked = nil
        do {
            // No connection: nothing to check against; the sheet already holds Save off while the computer is away.
            guard let client else { return }
            let result = try await client.routineSchedule(draft: requested)
            try Task.checkCancellation()
            guard draft == requested else { return }
            preview = result
            checked = requested
        } catch {
            guard !Task.isCancelled, draft == requested else { return }
            previewError = error.localizedDescription
        }
    }

    /// The job's trigger as the routines API's trigger type; nil when it has none the form can show.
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
            // The common shapes read as Every day, Weekdays or Weekly even when the host can't be asked.
            let f = draft.expression.split(whereSeparator: \.isWhitespace).map(String.init)
            if f.count == 5, f[2] == "*", f[3] == "*", let m = Int(f[0]), (0..<60).contains(m), let h = Int(f[1]), (0..<24).contains(h) {
                if f[4] == "*" {
                    draft.calendarStyle = "daily"
                } else if f[4] == "1-5" {
                    draft.calendarStyle = "weekdays"
                } else if let day = Int(f[4]), (0...6).contains(day) {
                    draft.calendarStyle = "weekly"
                    draft.weekday = day
                }
                if draft.calendarStyle != "custom" {
                    draft.hour = h
                    draft.minute = m
                }
            }
        }
        return draft
    }
}

/// Chips for the kind of When, then the fields it needs, then one quiet line saying what the host read. A schedule the
/// chips can't say (a raw cron an agent wrote) gets a sixth chip, "Custom", so it shows and stays editable as it is.
struct RoutineWhenFields: View {
    @Bindable var model: RoutineWhenModel

    private static let weekdays = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"]
    private static let units: [(id: Int64, label: String)] = [(60, "minutes"), (3600, "hours"), (86_400, "days")]

    /// Which chip is on: the calendar style for a cron, else the kind.
    private var choice: String { model.draft.kind == "cron" ? model.draft.calendarStyle : model.draft.kind }

    private var chips: [(id: String, label: String)] {
        var all: [(id: String, label: String)] = [
            (id: "daily", label: "Every day"), (id: "weekdays", label: "Weekdays"), (id: "weekly", label: "Weekly"),
            (id: "interval", label: "Every few hours"), (id: "once", label: "Once"),
        ]
        if choice == "custom" { all.insert((id: "custom", label: "Custom"), at: 0) }
        return all
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ChipFlow {
                ForEach(chips, id: \.id) { chip in
                    RoutineChip(label: chip.label, on: chip.id == choice) { choose(chip.id) }
                }
            }
            .padding(.leading, 4)
            fields
            summary
        }
    }

    @ViewBuilder private var fields: some View {
        switch model.draft.kind {
        case "interval": intervalFields
        case "once": onceFields
        default: cronFields
        }
    }

    @ViewBuilder private var cronFields: some View {
        if model.draft.calendarStyle == "custom" {
            SettingRow("Cron", icon: "chevron.left.forwardslash.chevron.right") {
                TextField("Cron", text: $model.draft.expression, prompt: Text("0 9 * * 1-5").foregroundStyle(Palette.tertiary))
                    .font(.body.monospaced()).autocorrectionDisabled().textInputAutocapitalization(.never)
                    .multilineTextAlignment(.trailing).frame(width: 130)
            }
        } else {
            if model.draft.calendarStyle == "weekly" {
                SettingMenuRow("Day", icon: "calendar", selection: $model.draft.weekday,
                               options: Self.weekdays.enumerated().map { ($0.offset, $0.element) })
            }
            SettingRow("Time", icon: "clock") {
                DatePicker("Time", selection: timeOfDay, displayedComponents: .hourAndMinute).labelsHidden()
            }
        }
        SettingRow("Time zone", icon: "globe") {
            TextField("Time zone", text: $model.draft.zone, prompt: Text("Asia/Taipei").foregroundStyle(Palette.tertiary))
                .autocorrectionDisabled().textInputAutocapitalization(.never)
                .multilineTextAlignment(.trailing).frame(width: 130)
        }
    }

    private var intervalFields: some View {
        SettingRow("Every", icon: "repeat") {
            HStack(spacing: 8) {
                TextField("Amount", text: $model.draft.amount).keyboardType(.numberPad).multilineTextAlignment(.trailing).frame(width: 44)
                ChoicePicker(selection: $model.draft.unit, options: Self.units, fitsAvailableWidth: true)
            }
        }
    }

    private var onceFields: some View {
        SettingRow("Runs at", icon: "calendar") {
            DatePicker("Runs at", selection: $model.draft.date).labelsHidden()
        }
    }

    /// The draft keeps hour and minute as numbers; the picker wants a date.
    private var timeOfDay: Binding<Date> {
        Binding {
            Calendar.current.date(bySettingHour: model.draft.hour, minute: model.draft.minute, second: 0, of: .now) ?? .now
        } set: {
            let parts = Calendar.current.dateComponents([.hour, .minute], from: $0)
            model.draft.hour = parts.hour ?? 0
            model.draft.minute = parts.minute ?? 0
        }
    }

    /// What the host read, or why it can't: "Every day at 7:30", and the next run under it.
    @ViewBuilder private var summary: some View {
        if let error = model.previewError {
            PageErrorLine(error)
        } else if let preview = model.current {
            VStack(alignment: .leading, spacing: 2) {
                Text(preview.summary).font(.footnote.weight(.medium)).foregroundStyle(Palette.secondary)
                if let next = preview.nextRunAt {
                    Text("First run \(Date(milliseconds: next).formatted(date: .abbreviated, time: .shortened))")
                        .font(.footnote).foregroundStyle(Palette.tertiary)
                }
                if let warning = preview.warning { Text(warning).font(.footnote).foregroundStyle(Palette.tertiary) }
            }
            .padding(.leading, 4)
        }
    }

    private func choose(_ id: String) {
        switch id {
        case "interval":
            model.draft.kind = "interval"
        case "once":
            model.draft.kind = "once"
            // A past time is refused by the host; start from the next hour.
            if model.draft.date < .now { model.draft.date = .now.addingTimeInterval(3600) }
        case "custom":
            break
        default:
            model.draft.kind = "cron"
            model.draft.calendarStyle = id
        }
    }
}

private struct RoutineChip: View {
    let label: String
    let on: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(label)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(on ? Palette.background : Palette.text)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(on ? Palette.text : Palette.bubbleAgent, in: Capsule())
                .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// Chips that wrap onto the next line instead of scrolling sideways.
private struct ChipFlow: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(proposal.width ?? .infinity, subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let laid = arrange(bounds.width, subviews)
        for (index, origin) in laid.origins.enumerated() {
            subviews[index].place(at: CGPoint(x: bounds.minX + origin.x, y: bounds.minY + origin.y), proposal: .unspecified)
        }
    }

    private func arrange(_ width: CGFloat, _ subviews: Subviews) -> (origins: [CGPoint], size: CGSize) {
        var x: CGFloat = 0
        var y: CGFloat = 0
        var rowHeight: CGFloat = 0
        var widest: CGFloat = 0
        var origins: [CGPoint] = []
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                x = 0
                y += rowHeight + spacing
                rowHeight = 0
            }
            origins.append(CGPoint(x: x, y: y))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            widest = max(widest, x - spacing)
        }
        return (origins, CGSize(width: widest, height: y + rowHeight))
    }
}
