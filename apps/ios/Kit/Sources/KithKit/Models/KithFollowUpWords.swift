import Foundation

/// The words on a follow-up's row (designer spec, Routines › Follow-ups). The Mac twin is `shared/follow-ups.ts`.
/// No pronouns for people anywhere in here.
extension KithFollowUp {
    public static let footer = "Ones you ask for go off on time. The rest wait out quiet hours, 22–7."

    /// Held for quiet hours: it fires at `notify.until`.
    public var isHeld: Bool { state == .coming && notify?.kind == .held }

    /// When a coming row's tile shows: the held time when held, else the set time.
    public var shownAt: Date { isHeld ? (notify?.until ?? at) : at }

    /// "15:00", "3:45": 24 hour clock, hour unpadded.
    public static func clock(_ date: Date, calendar: Calendar = .current) -> String {
        let c = calendar.dateComponents([.hour, .minute], from: date)
        return String(format: "%d:%02d", c.hour ?? 0, c.minute ?? 0)
    }

    /// The time tile: the day over the time. TODAY, a weekday within the week, else "12 DEC".
    public func tile(now: Date = .now, calendar: Calendar = .current) -> (day: String, time: String) {
        let when = shownAt
        guard when != .distantFuture else { return ("", "") }
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: now), to: calendar.startOfDay(for: when)).day ?? 0
        let day: String
        if days == 0 {
            day = "TODAY"
        } else if days > 0 && days < 7 {
            day = Self.weekdays[calendar.component(.weekday, from: when) - 1]
        } else {
            day = "\(calendar.component(.day, from: when)) \(Self.months[calendar.component(.month, from: when) - 1])"
        }
        return (day, Self.clock(when, calendar: calendar))
    }

    private static let weekdays = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"]
    private static let months = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"]

    /// The line under the title; empty when there is nothing to say (a coming row with no quote).
    public func stateLine(calendar: Calendar = .current) -> String {
        switch state {
        case .coming:
            if isHeld { return "Quiet hours · set for \(Self.clock(shownAt, calendar: calendar))" }
            guard let quote, !quote.isEmpty else { return ownerRequested ? "You asked" : "" }
            return ownerRequested ? "You: “\(quote)”" : "“\(quote)”"
        case .fired:
            if notify?.kind == .silent {
                return notify?.countToday.map { "Posted without sound · \($0) today already" } ?? "Posted without sound"
            }
            let posted = endedAt.map { "Posted \(Self.clock($0, calendar: calendar))" } ?? "Posted"
            guard let why = endedWhy, !why.isEmpty, why.lowercased() != "posted" else { return posted }
            return "\(posted) · \(why)"
        case .expired:
            return endedWhy.flatMap { $0.isEmpty ? nil : "Not needed · \($0)" } ?? "Not needed"
        case .cancelled:
            return cancelledLine(calendar: calendar)
        }
    }

    /// "Cancelled by you 10:12", or the agent's own name and why when the host's sentence names the agent
    /// ("cancelled by personal: trip moved").
    private func cancelledLine(calendar: Calendar) -> String {
        let why = (endedWhy ?? "").trimmingCharacters(in: .whitespaces)
        let prefix = "cancelled by "
        if why.lowercased().hasPrefix(prefix) {
            let rest = why.dropFirst(prefix.count)
            let cut = rest.firstIndex { $0 == ":" || $0 == "·" }
            let name = (cut.map { rest[..<$0] } ?? rest).trimmingCharacters(in: .whitespaces)
            let reason = cut.map { rest[rest.index(after: $0)...].trimmingCharacters(in: .whitespaces) } ?? ""
            if let agent, name.lowercased() == agent.lowercased() {
                return reason.isEmpty ? "Cancelled by \(agent)" : "Cancelled by \(agent) · \(reason)"
            }
        } else if !why.isEmpty {
            return "Cancelled · \(why)"
        }
        return "Cancelled by you" + (endedAt.map { " \(Self.clock($0, calendar: calendar))" } ?? "")
    }
}
