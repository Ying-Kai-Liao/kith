import Foundation

/// The one describer for schedules, used by the agent page (`KithSchedule.plainCron`) and the routine rows
/// (`RoutineSummary`). Wording follows the designer's board: "Every day at 7:43", "Weekdays at 7:30", "Fridays at 20:07",
/// "Mon, Wed and Fri at 9:00", "Every 2 hours", "On the 1st at 9:00". 24-hour times, no leading zero on the hour.
/// Anything it can't put in words is `custom`; the raw cron belongs on the routine's own detail page only.
public enum ScheduleWords {
    public static let custom = "Custom schedule"
    public static let webhook = "When its webhook is called"

    private static let short = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    private static let long = ["Sundays", "Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays"]
    private static let dayNames = ["sun": 0, "mon": 1, "tue": 2, "wed": 3, "thu": 4, "fri": 5, "sat": 6]

    /// Five-field cron (minute hour day-of-month month day-of-week). Nil for anything beyond the common shapes.
    public static func cron(_ expression: String) -> String? {
        let f = expression.split(whereSeparator: \.isWhitespace).map(String.init)
        guard f.count == 5, f[3] == "*" else { return nil }
        let (minute, hour, dom, dow) = (f[0], f[1], f[2], f[4])
        if dom != "*" {
            guard dow == "*", let d = Int(dom), (1...31).contains(d), let times = timeList(hour, minute) else { return nil }
            return "On the \(ordinal(d)) at \(times)"
        }
        if let n = step(minute), hour == "*", dow == "*" { return n == 1 ? "Every minute" : "Every \(n) minutes" }
        if minute == "*", hour == "*", dow == "*" { return "Every minute" }
        guard let m = Int(minute), (0..<60).contains(m) else { return nil }
        if hour == "*" { return dow == "*" ? (m == 0 ? "Every hour" : "Every hour at :\(pad(m))") : nil }
        if let n = step(hour) { return m == 0 && dow == "*" ? (n == 1 ? "Every hour" : "Every \(n) hours") : nil }
        guard let times = timeList(hour, minute), let days = dayList(dow) else { return nil }
        switch days {
        case [0, 1, 2, 3, 4, 5, 6]: return "Every day at \(times)"
        case [1, 2, 3, 4, 5]: return "Weekdays at \(times)"
        case [0, 6]: return "Weekends at \(times)"
        default:
            if days.count == 1 { return "\(long[days[0]]) at \(times)" }
            let names = days.map { short[$0] }
            return names.dropLast().joined(separator: ", ") + " and " + names[names.count - 1] + " at \(times)"
        }
    }

    /// "Every 2 hours", "Every 30 minutes", "Every day", "Every 90 seconds"; the largest unit that divides evenly.
    public static func every(_ seconds: Int64) -> String? {
        guard seconds > 0 else { return nil }
        for (unit, name) in [(Int64(86_400), "day"), (3_600, "hour"), (60, "minute"), (1, "second")] where seconds % unit == 0 {
            let n = seconds / unit
            return n == 1 ? "Every \(name)" : "Every \(n) \(name)s"
        }
        return nil
    }

    /// "Once · Fri 7 Nov 9:00".
    public static func once(_ date: Date) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "EEE d MMM H:mm"
        return "Once · " + f.string(from: date)
    }

    /// The hours of a cron ("9" or "9,17") with one minute, as "9:00" or "9:00 and 17:00".
    private static func timeList(_ hour: String, _ minute: String) -> String? {
        guard let m = Int(minute), (0..<60).contains(m) else { return nil }
        let hours = hour.split(separator: ",", omittingEmptySubsequences: false).map { Int($0) }
        guard !hours.isEmpty, hours.allSatisfy({ $0.map { (0..<24).contains($0) } ?? false }) else { return nil }
        return hours.compactMap { $0 }.map { "\($0):\(pad(m))" }.joined(separator: " and ")
    }

    /// The days of the week a cron field names, sorted, 0 = Sunday; nil when it can't be read.
    private static func dayList(_ field: String) -> [Int]? {
        if field == "*" { return [0, 1, 2, 3, 4, 5, 6] }
        var set = Set<Int>()
        for part in field.lowercased().split(separator: ",", omittingEmptySubsequences: false) {
            let ends = part.split(separator: "-", omittingEmptySubsequences: false).map { day(String($0)) }
            if ends.count == 1, let d = ends[0] {
                set.insert(d)
            } else if ends.count == 2, let a = ends[0], let b = ends[1], a <= b {
                set.formUnion(a...b)
            } else {
                return nil
            }
        }
        return set.isEmpty ? nil : set.sorted()
    }

    private static func day(_ s: String) -> Int? {
        if let n = Int(s), (0...7).contains(n) { return n % 7 }
        return dayNames[s]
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
}
