#if DEBUG
import KithKit
import SwiftUI

/// A fake computer for previews and screenshots: invented work, never anyone's real chats.
public final class WorkDemoHost: WorkHost, @unchecked Sendable {
    public init() {}
    public func workItems(project: String?, agent: String?) async throws -> WorkAnswer { WorkDemo.answer() }
}

public enum WorkDemo {
    static let now = Int64(Date().timeIntervalSince1970 * 1000)
    static let harbour = WorkItem.Project(id: "harbour", name: "Harbour app")
    static let site = WorkItem.Project(id: "site", name: "Studio site")

    static func item(_ id: String, _ title: String, _ project: WorkItem.Project?, _ agents: [String], _ state: WorkState,
                     _ line: String, minutes: Int64, waitingOn: String? = nil, doneWord: String? = nil) -> WorkItem {
        let at = now - minutes * 60_000
        return WorkItem(id: id, title: title, project: project, agents: agents, state: state, line: line,
                        ask: state == .yourTurn ? .init(entryId: "e-\(id)", chat: agents.last ?? "mira") : nil,
                        waitingOn: waitingOn, doneWord: doneWord, updatedAt: at, doneAt: state.isFinished ? at : nil)
    }

    public static func answer() -> WorkAnswer {
        WorkAnswer(items: [
            item("w1", "Tide table update", harbour, ["otto", "mira"], .yourTurn, "Ship tonight or Monday?", minutes: 40),
            item("w2", "Map zoom fix", harbour, ["otto"], .moving, "fixing the zoom limits", minutes: 6),
            item("w3", "Ferry times", harbour, ["juno"], .waiting, "asked for the new timetable", minutes: 6_000, waitingOn: "the ferry office"),
            item("w4", "Footer rename", harbour, ["otto"], .quiet, "Waiting for a second look", minutes: 3_000),
            item("w5", "Intro copy", harbour, ["mira"], .done, "", minutes: 2_880, doneWord: "Merged"),
            item("w6", "Launch reel", nil, ["juno"], .yourTurn, "Lo-fi or acoustic?", minutes: 12),
            item("w7", "Gallery grid", site, ["mira"], .moving, "warming the colour", minutes: 20),
        ], doneThisWeek: ["harbour": 3, "site": 1], earlier: ["harbour": 42], rev: 1)
    }

    @MainActor
    public static func make() -> WorkSource {
        let host = WorkDemoHost()
        let store = WorkStore(host: { host })
        let bots = Dictionary(uniqueKeysWithValues: FeedDemo.bots.map { ($0.id, $0) })
        return WorkSource(id: "demo", hostName: "Studio Mac", work: store, bots: { bots })
    }
}

private struct WorkPreviewHost: View {
    let source = WorkDemo.make()
    var body: some View {
        NavigationStack { WorkView(sources: [source]) { _, _, _ in } }
    }
}

#Preview("Work, light") { WorkPreviewHost().preferredColorScheme(.light) }
#Preview("Work, dark") { WorkPreviewHost().preferredColorScheme(.dark) }
#endif
