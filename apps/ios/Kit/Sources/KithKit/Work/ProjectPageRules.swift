import Foundation

/// The rules of the owner's project page that are not drawing: which computer's answer is the page, which sections
/// are drawn, when one is stale, and the words the app builds itself (the footer, the times). Pure, so they are tested
/// without a screen. Spec: designer-project-page.md sections 1 to 5.
public enum ProjectPageRules {
    public enum Choice: Hashable, Sendable {
        /// The page of this computer's answer.
        case bound(ComputerID, HostContract.ProjectPage)
        /// Today's page: no computer binds the project, or none could say.
        case unbound
    }

    /// The computer whose answer is bound with the highest `rev`; the order of `answers` (the computers' order)
    /// breaks a tie. A computer that failed or doesn't know the call is a nil answer.
    public static func choose(_ answers: [(computer: ComputerID, page: HostContract.ProjectPage?)]) -> Choice {
        var best: (ComputerID, HostContract.ProjectPage)?
        for answer in answers {
            guard let page = answer.page, page.bound else { continue }
            if best == nil || page.rev > best!.1.rev { best = (answer.computer, page) }
        }
        return best.map { .bound($0.0, $0.1) } ?? .unbound
    }

    /// The sections the page draws, in the kind's order: a `glance` section is Work's, and a section whose `source` or
    /// `place` this version doesn't know is skipped (the contract's rule), and so is one with nothing to say: empty
    /// with no `empty` sentence.
    public static func drawn(_ sections: [HostContract.PageSection]) -> [HostContract.PageSection] {
        sections.filter { section in
            guard section.source == .blocks, section.place == .page else { return false }
            return hasBlocks(section) || emptyWords(section) != nil
        }
    }

    public static func hasBlocks(_ section: HostContract.PageSection) -> Bool {
        section.state == .filled && !(section.blocks ?? []).isEmpty
    }

    /// The kind's sentence for a section with nothing in it; nil when it has blocks or no sentence.
    public static func emptyWords(_ section: HostContract.PageSection) -> String? {
        guard !hasBlocks(section), let words = section.empty, !words.isEmpty else { return nil }
        return words
    }

    // MARK: Time

    /// The contract's `at`, `freshFor` and `failedAt` are epoch milliseconds (HostContract.PageSection). The one place
    /// that knows: a unit fix is this line.
    public static func date(_ epoch: Int64) -> Date { Date(timeIntervalSince1970: Double(epoch) / 1000) }
    public static func milliseconds(_ date: Date) -> Int64 { Int64(date.timeIntervalSince1970 * 1000) }

    /// Past its `freshFor` since it was filled. A section with no `at` or no `freshFor` is never stale; `offline`
    /// (the answer is a cached one) makes every filled section show when it was filled.
    public static func isStale(at: Int64?, freshFor: Int64?, now: Date, offline: Bool = false) -> Bool {
        guard let at else { return false }
        if offline { return true }
        guard let freshFor else { return false }
        return milliseconds(now) - at > freshFor
    }

    /// "9:40" today, "Yesterday 9:40", "Mon 9:40" within six days, "2 Dec" before.
    public static func timeWord(_ epoch: Int64, now: Date = .now, calendar: Calendar = .current, locale: Locale = .current) -> String {
        let then = date(epoch)
        let clock = then.formatted(Date.FormatStyle(date: .omitted, time: .shortened, locale: locale, calendar: calendar,
                                                    timeZone: calendar.timeZone))
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: then), to: calendar.startOfDay(for: now)).day ?? 0
        switch days {
        case ..<1: return clock
        case 1: return "Yesterday \(clock)"
        case 2...6:
            let weekday = then.formatted(Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone).weekday(.abbreviated))
            return "\(weekday) \(clock)"
        default:
            return then.formatted(Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone).day().month(.abbreviated))
        }
    }

    /// "2h ago", "3d ago".
    public static func agoWord(_ epoch: Int64, now: Date = .now) -> String {
        let ago = WorkTime.ago(epoch, now: now)
        return ago == "now" ? "just now" : "\(ago) ago"
    }

    // MARK: Words

    /// "Release template · coder fills it after each merge": built here from the answer, never written by a fill.
    public static func footer(kind: String, agent: String?, when: String?) -> String {
        var words = "\(kind) template"
        guard let agent, !agent.isEmpty else { return words }
        words += " \u{00B7} \(agent) fills it"
        if let when, !when.isEmpty { words += " \(when)" }
        return words
    }

    /// The bar's second line read aloud: "Kith, Release, with coder, architect and devops".
    public static func spoken(project: String, kind: String, members: [String]) -> String {
        guard !members.isEmpty else { return "\(project), \(kind)" }
        let list = members.count == 1 ? members[0] : members.dropLast().joined(separator: ", ") + " and " + members[members.count - 1]
        return "\(project), \(kind), with \(list)"
    }

    /// "N topics" for the Topics title's trailing count.
    public static func topicCount(_ total: Int) -> String { total == 1 ? "1 topic" : "\(total) topics" }

    // MARK: People

    /// The faces in the bar: the kind's owner first, then the agents of the project's topics by most recent
    /// (the last to speak in a topic first), none twice, at most `limit`.
    public static func members(owner: String?, topics: [WorkEntry], limit: Int = 3) -> [String] {
        var out: [String] = []
        func add(_ id: String) { if !id.isEmpty, !out.contains(id) { out.append(id) } }
        if let owner { add(owner) }
        for entry in topics.sorted(by: { $0.topic.updatedAt > $1.topic.updatedAt }) {
            for agent in entry.topic.agents.reversed() { add(agent) }
        }
        return Array(out.prefix(limit))
    }
}
