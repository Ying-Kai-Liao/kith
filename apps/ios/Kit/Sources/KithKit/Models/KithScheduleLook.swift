import Foundation

/// A routine's picture: when it runs as a big time over a small unit ("7:00" over nothing, "2 h" over "every",
/// "12:30" over "M–F"). Routines that start on an event have no time, so no tile.
public struct ScheduleTile: Hashable, Sendable {
    public var big: String
    public var top: String

    public init(big: String, top: String) {
        self.big = big
        self.top = top
    }
}

/// What a routine's row in a list says: one subtitle with shorter variants, and the one thing at its end.
public struct ScheduleRowLine: Hashable, Sendable {
    public enum End: Hashable, Sendable { case chevron, busy, runAgain }

    public var text: String
    public var shorter: [String]
    /// The text names a problem (the last run failed).
    public var warning: Bool
    /// A paused routine.
    public var dimmed: Bool
    public var end: End
}

public extension KithSchedule {
    /// The cron the job runs on, from `cron` or a cron trigger.
    private var cronExpression: String? {
        if let cron, !cron.isEmpty { return cron }
        if let trigger, trigger.type == "cron", let expr = trigger.expr, !expr.isEmpty { return expr }
        return nil
    }

    /// The last run did not end well. Kith writes `done`, `running` or nothing; anything else is a problem worth a word.
    var lastRunFailed: Bool {
        guard let status = lastStatus?.lowercased() else { return false }
        return !["done", "ok", "success", "running"].contains(status)
    }

    /// The routine's When as a tile; nil for an event or a link, and for a schedule that has no short form.
    func tile(now: Date = .now, timeZone: TimeZone = .current) -> ScheduleTile? {
        if let expr = cronExpression { return Self.cronTile(expr) }
        guard let trigger else { return nil }
        switch trigger.type {
        case "interval": return trigger.every.flatMap(Self.intervalTile)
        case "once": return trigger.at.map { Self.onceTile($0.date, now: now, timeZone: timeZone) }
        default: return nil
        }
    }

    /// The When in words without the time of day when the tile already shows it: "Every day", "Weekdays", "Sundays",
    /// "Every 2 hours", "Once · Thursday", "Its link is called". A schedule with no tile keeps its full words.
    func cadence(now: Date = .now, timeZone: TimeZone = .current) -> String {
        if let expr = cronExpression {
            let text = ScheduleWords.cron(expr) ?? ScheduleWords.custom
            guard Self.cronTile(expr) != nil, let at = text.range(of: " at ") else { return text }
            return String(text[..<at.lowerBound])
        }
        guard let trigger else { return "" }
        switch trigger.type {
        case "interval": return trigger.every.flatMap(ScheduleWords.every) ?? ScheduleWords.custom
        case "once": return trigger.at.map { "Once · " + Self.dayWord($0.date, now: now, timeZone: timeZone) } ?? "Once"
        case "webhook": return "Its link is called"
        case "event": return "An event happens"
        default: return ""
        }
    }

    /// The row's second line, and what sits at its end: a busy orb while it runs, "Run again" after a failure.
    func rowLine(now: Date = .now, timeZone: TimeZone = .current) -> ScheduleRowLine {
        let cad = cadence(now: now, timeZone: timeZone)
        func joined(_ tail: String) -> String { cad.isEmpty ? tail.prefix(1).uppercased() + tail.dropFirst() : cad + " · " + tail }
        if isRunning {
            return ScheduleRowLine(text: joined("running now"), shorter: [cad], warning: false, dimmed: false, end: .busy)
        }
        if paused { return ScheduleRowLine(text: "Paused", shorter: [], warning: false, dimmed: true, end: .chevron) }
        if lastRunFailed, let last = lastRun {
            return ScheduleRowLine(text: "Failed " + Self.ago(last.date, now: now), shorter: [], warning: true, dimmed: false, end: .runAgain)
        }
        if lastRunFailed { return ScheduleRowLine(text: "Failed", shorter: [], warning: true, dimmed: false, end: .runAgain) }
        if let last = lastRun {
            return ScheduleRowLine(text: joined("done " + Self.ago(last.date, now: now)), shorter: [cad], warning: false, dimmed: false, end: .chevron)
        }
        if let next = nextRun, next.date > now {
            return ScheduleRowLine(text: joined("next in " + Self.until(next.date, now: now)), shorter: [cad], warning: false, dimmed: false, end: .chevron)
        }
        return ScheduleRowLine(text: cad.isEmpty ? "Never run" : cad, shorter: [], warning: false, dimmed: false, end: .chevron)
    }

    /// "7 h ago", "just now", "3 min ago", "4 d ago", or the date.
    static func ago(_ date: Date, now: Date = .now) -> String {
        let s = max(0, now.timeIntervalSince(date))
        switch s {
        case ..<60: return "just now"
        case ..<3600: return "\(Int(s / 60)) min ago"
        case ..<86_400: return "\(Int(s / 3600)) h ago"
        case ..<(86_400 * 30): return "\(Int(s / 86_400)) d ago"
        default: return date.formatted(.dateTime.month(.abbreviated).day().year())
        }
    }

    /// "40 min", "2 h", "3 d": how long until a time, in the words the rows use.
    static func until(_ date: Date, now: Date = .now) -> String {
        let s = max(0, date.timeIntervalSince(now))
        switch s {
        case ..<3600: return "\(max(1, Int(s / 60))) min"
        case ..<(48 * 3600): return "\(Int(s / 3600)) h"
        default: return "\(Int(s / 86_400)) d"
        }
    }

    /// "at 12:00" today, "tomorrow at 7:00", "Thu at 7:00": when the next run is, for a summary line.
    static func nextWord(_ date: Date, now: Date = .now, timeZone: TimeZone = .current) -> String {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = timeZone
        let parts = cal.dateComponents([.hour, .minute], from: date)
        let time = "\(parts.hour ?? 0):" + pad(parts.minute ?? 0)
        let days = cal.dateComponents([.day], from: cal.startOfDay(for: now), to: cal.startOfDay(for: date)).day ?? 0
        if days <= 0 { return "at " + time }
        if days == 1 { return "tomorrow at " + time }
        return format("EEE", date, timeZone) + " at " + time
    }

    // MARK: tiles

    private static func cronTile(_ expression: String) -> ScheduleTile? {
        let f = expression.split(whereSeparator: \.isWhitespace).map(String.init)
        guard f.count == 5, f[3] == "*" else { return nil }
        let (minute, hour, dom, dow) = (f[0], f[1], f[2], f[4])
        if dom == "*", dow == "*" {
            if let n = step(minute), hour == "*" { return ScheduleTile(big: "\(n) m", top: "every") }
            if minute == "0", let n = step(hour) { return ScheduleTile(big: "\(n) h", top: "every") }
        }
        guard let m = Int(minute), (0..<60).contains(m),
              let h = hour.split(separator: ",").first.flatMap({ Int($0) }), (0..<24).contains(h) else { return nil }
        let big = "\(h):" + pad(m)
        if dom != "*" {
            guard dow == "*", let d = Int(dom), (1...31).contains(d) else { return nil }
            return ScheduleTile(big: big, top: ordinal(d))
        }
        return ScheduleTile(big: big, top: dayTop(dow))
    }

    private static func intervalTile(_ seconds: Int64) -> ScheduleTile? {
        guard seconds > 0 else { return nil }
        let units: [(Int64, String)] = [(86_400, "d"), (3_600, "h"), (60, "m"), (1, "s")]
        guard let (unit, label) = units.first(where: { seconds % $0.0 == 0 }) else { return nil }
        return ScheduleTile(big: "\(seconds / unit) \(label)", top: "every")
    }

    private static func onceTile(_ date: Date, now: Date, timeZone: TimeZone) -> ScheduleTile {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = timeZone
        let parts = cal.dateComponents([.hour, .minute], from: date)
        let days = cal.dateComponents([.day], from: cal.startOfDay(for: now), to: cal.startOfDay(for: date)).day ?? 99
        let top: String
        switch days {
        case ...0: top = "today"
        case 1...6: top = format("EEE", date, timeZone).lowercased()
        default: top = format("d MMM", date, timeZone)
        }
        return ScheduleTile(big: "\(parts.hour ?? 0):" + pad(parts.minute ?? 0), top: top)
    }

    private static func dayWord(_ date: Date, now: Date, timeZone: TimeZone) -> String {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = timeZone
        let days = cal.dateComponents([.day], from: cal.startOfDay(for: now), to: cal.startOfDay(for: date)).day ?? 99
        switch days {
        case ...0: return "today"
        case 1: return "tomorrow"
        case 2...6: return format("EEEE", date, timeZone)
        default: return format("d MMM", date, timeZone)
        }
    }

    /// The small line over a time for the days it runs: nothing for every day.
    private static func dayTop(_ field: String) -> String {
        let names = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
        func day(_ s: Substring) -> Int? {
            if let n = Int(s), (0...7).contains(n) { return n % 7 }
            return names.firstIndex(of: s.lowercased())
        }
        var days = Set<Int>()
        for part in field.split(separator: ",", omittingEmptySubsequences: false) {
            let ends = part.split(separator: "-", omittingEmptySubsequences: false).map(day)
            if ends.count == 1, let d = ends[0] {
                days.insert(d)
            } else if ends.count == 2, let a = ends[0], let b = ends[1], a <= b {
                days.formUnion(a...b)
            } else {
                return ""
            }
        }
        switch days.sorted() {
        case [0, 1, 2, 3, 4, 5, 6]: return ""
        case [1, 2, 3, 4, 5]: return "M–F"
        case [0, 6]: return "wknd"
        case let list where list.count == 1: return names[list[0]]
        case let list: return "\(list.count) days"
        }
    }

    private static func step(_ field: String) -> Int? {
        guard field.hasPrefix("*/"), let n = Int(field.dropFirst(2)), n > 0 else { return nil }
        return n
    }

    private static func ordinal(_ n: Int) -> String {
        switch (n % 100, n % 10) {
        case (11...13, _): return "\(n)th"
        case (_, 1): return "\(n)st"
        case (_, 2): return "\(n)nd"
        case (_, 3): return "\(n)rd"
        default: return "\(n)th"
        }
    }

    private static func pad(_ n: Int) -> String { n < 10 ? "0\(n)" : "\(n)" }

    private static func format(_ pattern: String, _ date: Date, _ timeZone: TimeZone) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = timeZone
        f.dateFormat = pattern
        return f.string(from: date)
    }
}

public extension KithScheduleGroup {
    /// The agent with a failing routine first, then the one whose next run is soonest, then by name; an agent whose
    /// routines couldn't be read goes last (board R1: its one muted line is not what the page is about).
    static func busiestFirst(_ groups: [KithScheduleGroup]) -> [KithScheduleGroup] {
        func key(_ g: KithScheduleGroup) -> (Int, Date, String) {
            let failing = g.schedules.contains { $0.lastRunFailed && !$0.paused }
            let next = g.schedules.filter { !$0.paused }.compactMap { $0.nextRun?.date }.min() ?? .distantFuture
            return (g.error != nil ? 2 : failing ? 0 : 1, next, g.title)
        }
        return groups.sorted {
            let (a, b) = (key($0), key($1))
            if a.0 != b.0 { return a.0 < b.0 }
            if a.1 != b.1 { return a.1 < b.1 }
            return a.2.localizedCaseInsensitiveCompare(b.2) == .orderedAscending
        }
    }
}

/// How one of the last 14 days went for a routine, for the row of dots on its page.
public enum RunDay: Hashable, Sendable {
    case done, failed
    /// Nothing ran, or the run was skipped.
    case quiet

    /// The last 14 days, oldest first, today last. A day with a failed run is failed, else one with a finished run is done.
    public static func fortnight(_ runs: [KithScheduleRun], now: Date = .now, timeZone: TimeZone = .current) -> [RunDay] {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = timeZone
        let today = cal.startOfDay(for: now)
        var days = [RunDay](repeating: .quiet, count: 14)
        for run in runs {
            guard let date = run.date, let ago = cal.dateComponents([.day], from: cal.startOfDay(for: date), to: today).day,
                  (0..<14).contains(ago) else { continue }
            let index = 13 - ago
            if run.failed {
                days[index] = .failed
            } else if run.word != "Skipped", days[index] == .quiet {
                days[index] = .done
            }
        }
        return days
    }
}
