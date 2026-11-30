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
    static let harbour = WorkProject(id: "harbour", name: "Harbour app")
    static let site = WorkProject(id: "site", name: "Studio site")

    static func topic(_ id: String, _ title: String, _ project: WorkProject?, _ agents: [String], ask: String? = nil,
                      kind: WorkTopic.Kind = .thread, messages: Int = 8, minutes: Int64,
                      stops: [WorkTopic.Stop] = []) -> WorkTopic {
        WorkTopic(id: id, kind: kind, title: title, project: project, agents: agents,
                  ask: ask.map { .init(text: $0, entryId: "e-\(id)", chat: agents.last ?? "mira") },
                  kaiCount: 2, msgCount: messages, stops: stops, updatedAt: now - minutes * 60_000)
    }

    public static func answer() -> WorkAnswer {
        WorkAnswer(sections: [
            .init(project: harbour, topics: [
                topic("w1", "Tide table update", harbour, ["otto", "mira"], ask: "Ship tonight or Monday?", minutes: 40),
                topic("w2", "Map zoom fix", harbour, ["otto"], kind: .pr, messages: 14, minutes: 6,
                      stops: [.init(n: 1, state: "merged"), .init(n: 2, state: "open")]),
                topic("w3", "Ferry times", harbour, ["juno"], messages: 5, minutes: 6_000),
                topic("w4", "Footer rename", harbour, ["otto"], messages: 3, minutes: 3_000),
            ]),
            .init(project: site, topics: [
                topic("w5", "Gallery grid", site, ["mira"], minutes: 20),
            ]),
            .init(project: nil, topics: [
                topic("w6", "Launch reel", nil, ["juno"], ask: "Lo-fi or acoustic?", messages: 4, minutes: 12),
            ]),
        ], counts: WorkCounts(agentRunsWithoutYou: 23, smallChats: 9), rev: 1)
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
