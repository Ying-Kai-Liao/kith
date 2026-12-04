import Foundation

/// The words a routine row shows: its schedule, when it last ran and what needs attention. The host already sends
/// `triggerDescriptions`; these come first from the triggers themselves so a cron reads the same everywhere, and the
/// host's words (or the raw expression) cover what can't be put into words here.
public enum RoutineSummary {
    /// "Every day at 9:00", "Weekdays at 18:30", "Every hour"; "Custom schedule" when it can't be put into words.
    public static func schedule(_ routine: Routine) -> String {
        var parts: [String] = []
        for (i, trigger) in routine.triggers.enumerated() {
            let described = i < routine.triggerDescriptions.count ? routine.triggerDescriptions[i] : nil
            if let words = words(trigger) {
                parts.append(words)
            } else if let described, !described.isEmpty {
                parts.append(described)
            } else if let raw = raw(trigger) {
                parts.append(raw)
            }
        }
        if parts.isEmpty { parts = routine.triggerDescriptions.filter { !$0.isEmpty } }
        return parts.joined(separator: " · ")
    }

    /// What a trigger says when it can't be put in words: never the raw expression.
    private static func raw(_ trigger: RoutineTrigger) -> String? {
        trigger.type == "webhook" ? ScheduleWords.webhook : ScheduleWords.custom
    }

    private static func words(_ trigger: RoutineTrigger) -> String? {
        switch trigger.type {
        case "interval": return trigger.seconds.flatMap { ScheduleWords.every($0) }
        case "cron": return trigger.expression.flatMap { cron($0) }
        case "webhook": return ScheduleWords.webhook
        default: return nil
        }
    }

    /// Five-field cron in words; nil for anything beyond the common shapes.
    public static func cron(_ expression: String) -> String? { ScheduleWords.cron(expression) }

    /// The latest run of this routine, by start time.
    public static func lastRun(of routine: Routine, in runs: [RoutineRun]) -> RoutineRun? {
        runs.filter { $0.routineId == routine.id }.max { $0.createdAt < $1.createdAt }
    }

    /// "Last ran 2 hours ago", or "Never ran" when the host lists no run for it.
    public static func lastRan(_ run: RoutineRun?, now: Date = Date()) -> String {
        guard let run else { return "Never ran" }
        let at = Date(timeIntervalSince1970: Double(run.finishedAt ?? run.createdAt) / 1000)
        return "Last ran \(ago(now.timeIntervalSince(at)))"
    }

    static func ago(_ seconds: TimeInterval) -> String {
        let s = max(0, Int(seconds))
        if s < 60 { return "just now" }
        if s < 3_600 { return plural(s / 60, "minute") }
        if s < 86_400 { return plural(s / 3_600, "hour") }
        if s < 172_800 { return "yesterday" }
        return plural(s / 86_400, "day")
    }

    private static func plural(_ n: Int, _ unit: String) -> String { "\(n) \(unit)\(n == 1 ? "" : "s") ago" }

    /// The attention line: the reason the host gave, or that the last run failed. Nil when nothing needs attention.
    public static func attention(_ routine: Routine, lastRun: RoutineRun?) -> String? {
        if let error = routine.lastError, !error.isEmpty { return "Needs attention: \(error)" }
        if let lastRun, ["failed", "interrupted"].contains(lastRun.status) {
            let why = lastRun.detail.flatMap { $0.isEmpty ? nil : ": \($0)" } ?? ""
            return "Needs attention: last run \(lastRun.status)\(why)"
        }
        return nil
    }
}
