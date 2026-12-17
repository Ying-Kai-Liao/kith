import Foundation
import Testing
@testable import KithKit

private struct StubHost: WorkHost {
    var error: Error?
    func workItems(project: String?, agent: String?) async throws -> WorkAnswer {
        if let error { throw error }
        return WorkAnswer()
    }
}

@Suite struct AgentTopicsTests {
    @Test func countsNewestAndOnlyThisAgentsAsks() {
        let mine = WorkTopic(id: "m", title: "m", agents: ["a"], ask: .init(text: "Q?", entryId: "e1", chat: "a"), updatedAt: 5)
        let theirs = WorkTopic(id: "t", title: "t", agents: ["a", "b"], ask: .init(text: "Q?", entryId: "e2", chat: "b"), updatedAt: 9)
        let plain = (0..<6).map { WorkTopic(id: "p\($0)", title: "p", agents: ["a"], updatedAt: Int64(10 + $0)) }
        let answer = WorkAnswer(sections: [.init(topics: [mine, theirs]), .init(topics: plain)], rev: 1)
        let t = AgentTopics(answer, ownsChat: { $0 == "a" })
        #expect(t.count == 8 && t.waiting == 1 && t.status == "1 waiting on you")
        #expect(t.newest.count == AgentTopics.newestLimit && t.newest.first?.id == "p5")
        #expect(AgentTopics().status == "No topics yet" && AgentTopics(count: 1).status == "1 topic")
    }

    @Test func anOlderHostLeavesTheCardUnavailable() async {
        let host = StubHost(error: NSError(domain: "t", code: 1, userInfo: [NSLocalizedDescriptionKey: "unknown method: workItems"]))
        await #expect(throws: Error.self) { try await host.agentTopics("a") }
    }
}
