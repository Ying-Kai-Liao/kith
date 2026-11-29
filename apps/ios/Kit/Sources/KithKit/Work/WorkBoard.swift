import Foundation

/// What one computer lists, as the board reads it.
public struct WorkSnapshot: Sendable {
    public var computerId: ComputerID
    public var items: [WorkItem]
    public var doneThisWeek: [String: Int]
    public var earlier: [String: Int]

    public init(computerId: ComputerID, items: [WorkItem], doneThisWeek: [String: Int] = [:], earlier: [String: Int] = [:]) {
        self.computerId = computerId
        self.items = items
        self.doneThisWeek = doneThisWeek
        self.earlier = earlier
    }
}

/// An item and the computer it came from. Two computers can use the same item id: they are two rows.
public struct WorkEntry: Identifiable, Sendable, Hashable {
    public var computerId: ComputerID
    public var item: WorkItem
    public var id: String { "\(computerId)|\(item.id)" }
}

/// Home's section: one project (or "Not in a project") with its open items.
public struct WorkSection: Identifiable, Sendable, Hashable {
    /// "" for the items that are in no project.
    public var projectId: String
    public var name: String
    public var entries: [WorkEntry]
    public var id: String { projectId }
    public var inProject: Bool { !projectId.isEmpty }
}

/// A group on a project page.
public struct WorkGroup: Identifiable, Sendable, Hashable {
    public enum Kind: String, Sendable, CaseIterable {
        case yourTurn = "Your turn"
        case moving = "Moving"
        case waiting = "Waiting"
        case quiet = "Quiet"
        case doneThisWeek = "Done this week"
        case doneThisMonth = "Done this month"
    }

    public var kind: Kind
    public var entries: [WorkEntry]
    public var id: String { kind.rawValue }
    public var title: String { kind.rawValue }
}

/// A project page: its groups (empty ones left out) and how many older items there are.
public struct WorkProjectPage: Sendable, Hashable {
    public var projectId: String
    public var name: String
    public var groups: [WorkGroup]
    public var earlier: Int
}

/// Merges every computer's Work into Home's sections and the project pages. Pure, so it is tested without a screen.
public enum WorkBoard {
    public static let noProjectName = "Not in a project"
    static let day: Int64 = 86_400_000

    private static func rank(_ s: WorkState) -> Int {
        switch s {
        case .yourTurn: 0
        case .moving: 1
        case .waiting: 2
        case .quiet: 3
        case .done, .dropped: 4
        }
    }

    private static func entries(_ snapshots: [WorkSnapshot]) -> [WorkEntry] {
        snapshots.flatMap { snap in snap.items.map { WorkEntry(computerId: snap.computerId, item: $0) } }
    }

    /// Newest first; the id breaks a tie so the order never flickers between refreshes.
    private static func newestFirst(_ a: WorkEntry, _ b: WorkEntry) -> Bool {
        a.item.updatedAt != b.item.updatedAt ? a.item.updatedAt > b.item.updatedAt : a.id < b.id
    }

    /// Sections with a your-turn item first, then with a moving one, then by newest update; "Not in a project" last.
    /// Each lists only your turn, moving and waiting, in that order.
    public static func home(_ snapshots: [WorkSnapshot]) -> [WorkSection] {
        var byProject: [String: (name: String, entries: [WorkEntry])] = [:]
        var order: [String] = []
        for e in entries(snapshots) where e.item.state.isOnHome {
            let pid = e.item.project?.id ?? ""
            if byProject[pid] == nil {
                byProject[pid] = (e.item.project?.name ?? noProjectName, [])
                order.append(pid)
            }
            byProject[pid]?.entries.append(e)
        }
        let sections = order.map { pid -> WorkSection in
            let held = byProject[pid]!
            let sorted = held.entries.sorted {
                let (a, b) = (rank($0.item.state), rank($1.item.state))
                return a != b ? a < b : newestFirst($0, $1)
            }
            return WorkSection(projectId: pid, name: held.name, entries: sorted)
        }
        func tier(_ s: WorkSection) -> Int {
            if s.entries.contains(where: { $0.item.state == .yourTurn }) { return 0 }
            return s.entries.contains(where: { $0.item.state == .moving }) ? 1 : 2
        }
        func newest(_ s: WorkSection) -> Int64 { s.entries.map(\.item.updatedAt).max() ?? 0 }
        return sections.sorted {
            if $0.inProject != $1.inProject { return $0.inProject }
            let (a, b) = (tier($0), tier($1))
            if a != b { return a < b }
            return newest($0) != newest($1) ? newest($0) > newest($1) : $0.name < $1.name
        }
    }

    /// "Done this week · N": every computer's count, every project.
    public static func doneThisWeek(_ snapshots: [WorkSnapshot]) -> Int {
        snapshots.reduce(0) { $0 + $1.doneThisWeek.values.reduce(0, +) }
    }

    /// The project's page. Done items show for a month, finished within the last week under "Done this week"; older
    /// ones are only counted in `earlier`.
    public static func project(_ projectId: String, _ snapshots: [WorkSnapshot], now: Date = .now) -> WorkProjectPage {
        let nowMs = Int64(now.timeIntervalSince1970 * 1000)
        let mine = entries(snapshots).filter { ($0.item.project?.id ?? "") == projectId }
        let name = mine.compactMap(\.item.project?.name).first ?? noProjectName
        func finished(_ e: WorkEntry) -> Int64 { e.item.doneAt ?? e.item.updatedAt }
        func group(_ kind: WorkGroup.Kind, _ keep: (WorkEntry) -> Bool) -> WorkGroup {
            let done = kind == .doneThisWeek || kind == .doneThisMonth
            let sorted = mine.filter(keep).sorted { a, b in
                if done { return finished(a) != finished(b) ? finished(a) > finished(b) : a.id < b.id }
                return newestFirst(a, b)
            }
            return WorkGroup(kind: kind, entries: sorted)
        }
        let groups = [
            group(.yourTurn) { $0.item.state == .yourTurn },
            group(.moving) { $0.item.state == .moving },
            group(.waiting) { $0.item.state == .waiting },
            group(.quiet) { $0.item.state == .quiet },
            group(.doneThisWeek) { $0.item.state.isFinished && nowMs - finished($0) < 7 * day },
            group(.doneThisMonth) { $0.item.state.isFinished && nowMs - finished($0) >= 7 * day && nowMs - finished($0) < 30 * day },
        ].filter { !$0.entries.isEmpty }
        let older = snapshots.reduce(0) { $0 + ($1.earlier[projectId] ?? 0) }
        return WorkProjectPage(projectId: projectId, name: name, groups: groups, earlier: older)
    }
}

/// The short times a row shows.
public enum WorkTime {
    /// "now", "40m", "1h", "3d", "4 wk": how long ago, at a glance.
    public static func ago(_ ms: Int64, now: Date = .now) -> String {
        let seconds = max(0, Int64(now.timeIntervalSince1970) - ms / 1000)
        switch seconds {
        case ..<60: return "now"
        case ..<3600: return "\(seconds / 60)m"
        case ..<86_400: return "\(seconds / 3600)h"
        case ..<(14 * 86_400): return "\(seconds / 86_400)d"
        default: return "\(seconds / (7 * 86_400)) wk"
        }
    }

    /// A finished item's date: the weekday inside the last week, else "Oct 28".
    public static func day(_ ms: Int64, now: Date = .now) -> String {
        let date = Date(timeIntervalSince1970: Double(ms) / 1000)
        let f = DateFormatter()
        f.locale = .current
        f.setLocalizedDateFormatFromTemplate(now.timeIntervalSince(date) < 6 * 86_400 ? "EEE" : "MMMd")
        return f.string(from: date)
    }
}
