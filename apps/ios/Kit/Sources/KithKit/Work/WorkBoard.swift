import Foundation

/// What one computer lists, as the board reads it.
public struct WorkSnapshot: Sendable {
    public var computerId: ComputerID
    public var topics: [WorkTopic]
    public var counts: WorkCounts
    /// The projects this computer binds to a page kind, with their glance, by project id.
    public var glances: [String: ProjectGlance]

    public init(computerId: ComputerID, topics: [WorkTopic], counts: WorkCounts = WorkCounts(), glances: [String: ProjectGlance] = [:]) {
        self.computerId = computerId
        self.topics = topics
        self.counts = counts
        self.glances = glances
    }
}

/// A topic and the computer it came from. Two computers can use the same topic id: they are two rows.
public struct WorkEntry: Identifiable, Sendable, Hashable {
    public var computerId: ComputerID
    public var topic: WorkTopic
    public var id: String { "\(computerId)|\(topic.id)" }
}

/// Home's section: one project (or "Not in a project") with its newest topics.
public struct WorkSection: Identifiable, Sendable, Hashable {
    /// "" for the topics that are in no project.
    public var projectId: String
    public var name: String
    /// At most `WorkBoard.homeLimit`, open asks first, then newest.
    public var entries: [WorkEntry]
    /// All the project's topics, for "N topics".
    public var total: Int
    /// The page kind a computer binds the project to, with the glance blocks Work draws under the name; nil for an
    /// unbound project (every project on a host from before project pages).
    public var kind: HostContract.PageKind?
    public var glance: [Blocks.Block] = []
    public var id: String { projectId }
    public var inProject: Bool { !projectId.isEmpty }

    /// The rows Work draws: a bound project's glance stands in for the rest, so three; an unbound one keeps six.
    public var shownEntries: [WorkEntry] { kind == nil ? entries : Array(entries.prefix(WorkBoard.boundLimit)) }
}

/// A group on a project page.
public struct WorkGroup: Identifiable, Sendable, Hashable {
    public enum Kind: String, Sendable, CaseIterable {
        case yourTurn = "Your turn"
        case lastThreeDays = "Last 3 days"
        case earlier = "Earlier"
        /// The one group a search leaves.
        case matching = "Topics matching"
    }

    public var kind: Kind
    public var entries: [WorkEntry]
    /// What the section is called: "Earlier · 4", "Topics matching “x”".
    public var title: String
    public var id: String { kind.rawValue }
}

/// A project page: its groups (empty ones left out).
public struct WorkProjectPage: Sendable, Hashable {
    public var projectId: String
    public var name: String
    public var groups: [WorkGroup]
    public var total: Int

    /// How many rows the groups hold together.
    public var shown: Int { groups.reduce(0) { $0 + $1.entries.count } }

    /// The first `limit` rows, in group order; a group left with none is dropped. Titles keep their full counts.
    public func limited(_ limit: Int) -> WorkProjectPage {
        var left = limit
        var kept: [WorkGroup] = []
        for var g in groups where left > 0 {
            g.entries = Array(g.entries.prefix(left))
            left -= g.entries.count
            kept.append(g)
        }
        var page = self
        page.groups = kept
        return page
    }
}

/// Home's footer: what the host left out, summed over every computer.
public struct WorkNotShown: Sendable, Hashable {
    public var smallChats: Int
    public var isEmpty: Bool { smallChats == 0 }
}

/// Merges every computer's Work into Home's sections and the project pages. Pure, so it is tested without a screen.
public enum WorkBoard {
    public static let noProjectName = "Not in a project"
    public static let homeLimit = 6
    /// Rows under a bound project's glance on Work, and on its page before "N topics".
    public static let boundLimit = 3
    public static let pageTopicLimit = 6
    /// Rows on a project page before "Load more topics", and how many each press adds.
    public static let pageSize = 12
    static let day: Int64 = 86_400_000

    private static func entries(_ snapshots: [WorkSnapshot]) -> [WorkEntry] {
        snapshots.flatMap { snap in snap.topics.map { WorkEntry(computerId: snap.computerId, topic: $0) } }
    }

    /// Open asks first, then newest; the id breaks a tie so the order never flickers between refreshes.
    private static func askFirstNewest(_ a: WorkEntry, _ b: WorkEntry) -> Bool {
        if a.topic.isYourTurn != b.topic.isYourTurn { return a.topic.isYourTurn }
        return a.topic.updatedAt != b.topic.updatedAt ? a.topic.updatedAt > b.topic.updatedAt : a.id < b.id
    }

    /// A section per project, the ones with an open ask first, then newest; "Not in a project" last. Each lists up to
    /// six topics, open asks first, then newest.
    public static func home(_ snapshots: [WorkSnapshot]) -> [WorkSection] {
        var byProject: [String: (name: String, entries: [WorkEntry])] = [:]
        var order: [String] = []
        for e in entries(snapshots) {
            let pid = e.topic.project?.id ?? ""
            if byProject[pid] == nil {
                byProject[pid] = (e.topic.project?.name ?? noProjectName, [])
                order.append(pid)
            }
            byProject[pid]?.entries.append(e)
        }
        let sections = order.map { pid -> WorkSection in
            let held = byProject[pid]!
            let sorted = held.entries.sorted(by: askFirstNewest)
            var section = WorkSection(projectId: pid, name: held.name, entries: Array(sorted.prefix(homeLimit)), total: sorted.count)
            // The first computer (in order) that binds the project; the page itself takes the highest rev.
            if let glance = snapshots.lazy.compactMap({ $0.glances[pid] }).first {
                section.kind = glance.kind
                section.glance = glance.blocks
            }
            return section
        }
        func hasAsk(_ s: WorkSection) -> Bool { s.entries.first?.topic.isYourTurn ?? false }
        func newest(_ s: WorkSection) -> Int64 { s.entries.map(\.topic.updatedAt).max() ?? 0 }
        return sections.sorted {
            if $0.inProject != $1.inProject { return $0.inProject }
            if hasAsk($0) != hasAsk($1) { return hasAsk($0) }
            return newest($0) != newest($1) ? newest($0) > newest($1) : $0.name < $1.name
        }
    }

    /// A bound project's page rows: topics with an open ask first, then newest, from every computer; `total` is all of them.
    public static func projectTopics(_ projectId: String, _ snapshots: [WorkSnapshot], limit: Int = pageTopicLimit) -> (entries: [WorkEntry], total: Int) {
        let mine = entries(snapshots).filter { ($0.topic.project?.id ?? "") == projectId }.sorted(by: askFirstNewest)
        return (Array(mine.prefix(limit)), mine.count)
    }

    /// "Not shown": every computer's small chats; nil when there are none. Agent-only topics are listed, not counted.
    public static func notShown(_ snapshots: [WorkSnapshot]) -> WorkNotShown? {
        let n = WorkNotShown(smallChats: snapshots.reduce(0) { $0 + $1.counts.smallChats })
        return n.isEmpty ? nil : n
    }

    /// The project's page: topics with an ask, then the rest from the last three days, then everything older. A stale
    /// ask is not an ask. A search keeps the topics whose title, ask or project name contain it, in one group.
    public static func project(_ projectId: String, _ snapshots: [WorkSnapshot], now: Date = .now, query: String = "") -> WorkProjectPage {
        let nowMs = Int64(now.timeIntervalSince1970 * 1000)
        let mine = entries(snapshots).filter { ($0.topic.project?.id ?? "") == projectId }
        let name = mine.compactMap(\.topic.project?.name).first ?? noProjectName
        let q = query.trimmingCharacters(in: .whitespaces)
        if !q.isEmpty {
            let hits = mine.filter { e in
                [e.topic.title, e.topic.ask?.text ?? "", e.topic.project?.name ?? ""].contains { $0.localizedCaseInsensitiveContains(q) }
            }.sorted(by: askFirstNewest)
            let groups = hits.isEmpty ? [] : [WorkGroup(kind: .matching, entries: hits, title: "Topics matching “\(q)”")]
            return WorkProjectPage(projectId: projectId, name: name, groups: groups, total: mine.count)
        }
        func group(_ kind: WorkGroup.Kind, _ keep: (WorkEntry) -> Bool) -> WorkGroup {
            let held = mine.filter(keep).sorted(by: askFirstNewest)
            return WorkGroup(kind: kind, entries: held, title: kind == .earlier ? "Earlier · \(held.count)" : kind.rawValue)
        }
        func recent(_ e: WorkEntry) -> Bool { nowMs - e.topic.updatedAt < 3 * day }
        let groups = [
            group(.yourTurn) { $0.topic.isYourTurn },
            group(.lastThreeDays) { !$0.topic.isYourTurn && recent($0) },
            group(.earlier) { !$0.topic.isYourTurn && !recent($0) },
        ].filter { !$0.entries.isEmpty }
        return WorkProjectPage(projectId: projectId, name: name, groups: groups, total: mine.count)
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
}
