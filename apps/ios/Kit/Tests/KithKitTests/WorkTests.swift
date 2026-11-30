import Foundation
import Testing
@testable import KithKit

private let proj = WorkProject(id: "p1", name: "Harbour")
private let proj2 = WorkProject(id: "p2", name: "Site")
private let now = Date(timeIntervalSince1970: 2_000_000_000)
private let nowMs = Int64(2_000_000_000) * 1000
private func ago(_ days: Double) -> Int64 { nowMs - Int64(days * 86_400_000) }

private func topic(_ id: String, project: WorkProject? = proj, at: Int64 = nowMs, ask: Bool = false, stale: String? = nil) -> WorkTopic {
    WorkTopic(id: id, title: id, project: project, agents: ["a"],
              ask: ask ? .init(text: "Q?", entryId: "e-\(id)", chat: "a") : nil, staleAsk: stale, updatedAt: at)
}

private func snap(_ computer: String, _ topics: [WorkTopic], counts: WorkCounts = WorkCounts()) -> WorkSnapshot {
    WorkSnapshot(computerId: computer, topics: topics, counts: counts)
}

private func answer(_ rev: Int64, _ topics: WorkTopic..., counts: WorkCounts = WorkCounts()) -> WorkAnswer {
    WorkAnswer(sections: [.init(project: proj, topics: topics)], counts: counts, rev: rev)
}

private final class WorkHostStub: WorkHost, @unchecked Sendable {
    var answers: [WorkAnswer] = []
    var error: Error?
    var calls = 0
    func workItems(project: String?, agent: String?) async throws -> WorkAnswer {
        calls += 1
        if let error { throw error }
        return answers[min(calls, answers.count) - 1]
    }
}

@Suite struct WorkTopicDecodingTests {
    private func decode(_ json: String) throws -> WorkAnswer {
        try JSONDecoder().decode(WorkAnswer.self, from: Data(json.utf8))
    }

    @Test func aFullTopicDecodes() throws {
        let a = try decode("""
        {"sections":[{"project":{"id":"p1","name":"Harbour"},"topics":[{"id":"w1","kind":"pr","title":"Tide",
        "project":{"id":"p1","name":"Harbour"},"agents":["otto","mira"],
        "ask":{"text":"Ship?","entryId":"e1","chat":"mira","thread":"t1"},"staleAsk":null,"kaiCount":2,"msgCount":9,
        "threadCount":3,"stops":[{"n":1,"title":"a","state":"merged"},{"n":2}],"updatedAt":5}]}],
        "counts":{"agentRunsWithoutYou":4,"smallChats":2},"rev":7}
        """)
        #expect(a.rev == 7 && a.counts.agentRunsWithoutYou == 4 && a.counts.smallChats == 2)
        let t = a.sections[0].topics[0]
        #expect(t.kind == .pr && t.project?.name == "Harbour" && t.agents == ["otto", "mira"])
        #expect(t.ask?.text == "Ship?" && t.ask?.chat == "mira" && t.ask?.thread == "t1" && t.isYourTurn)
        #expect(t.kaiCount == 2 && t.msgCount == 9 && t.threadCount == 3 && t.merged == 1 && t.updatedAt == 5)
    }

    @Test func anUnknownKindReadsAsAThreadAndMissingFieldsAreFine() throws {
        let a = try decode(#"{"sections":[{"topics":[{"id":"w1","kind":"sideways","title":"T","updatedAt":1}]}],"rev":1}"#)
        let t = a.sections[0].topics[0]
        #expect(t.kind == .thread && t.project == nil && t.ask == nil && t.agents.isEmpty && t.stops.isEmpty)
        #expect(a.counts == WorkCounts())
    }

    @Test func aStaleAskIsNotYourTurn() throws {
        let a = try decode(#"{"sections":[{"topics":[{"id":"w1","title":"T","staleAsk":"Old question?"}]}],"rev":1}"#)
        #expect(a.sections[0].topics[0].staleAsk == "Old question?" && !a.sections[0].topics[0].isYourTurn)
    }

    @Test func oneBadTopicCostsOnlyItself() throws {
        let a = try decode(#"{"sections":[{"topics":[{"title":"no id"},{"id":"ok","title":"T"}]}],"rev":1}"#)
        #expect(a.sections[0].topics.map(\.id) == ["ok"])
    }

    @Test func aTopicTakesItsSectionsProject() throws {
        let a = try decode(#"{"sections":[{"project":{"id":"p1","name":"Harbour"},"topics":[{"id":"x","title":"T"}]}],"rev":1}"#)
        #expect(a.topics.map(\.project?.id) == ["p1"])
    }
}

@Suite struct WorkBoardTests {
    @Test func homeCapsASectionAtSixWithOpenAsksFirstThenNewest() {
        var topics = (0..<8).map { topic("t\($0)", at: nowMs - Int64($0) * 1000) }
        topics.append(topic("old-ask", at: 1, ask: true))
        let s = WorkBoard.home([snap("c", topics)])
        #expect(s.count == 1 && s[0].total == 9)
        #expect(s[0].entries.map(\.topic.id) == ["old-ask", "t0", "t1", "t2", "t3", "t4"])
    }

    @Test func sectionsOrderAskThenNewestWithNoProjectLast() {
        let s = WorkBoard.home([snap("c", [
            topic("a", project: WorkProject(id: "pa", name: "A"), at: 900),
            topic("b", project: WorkProject(id: "pb", name: "B"), at: 100),
            topic("c", project: WorkProject(id: "pc", name: "C"), at: 50, ask: true),
            topic("d", project: WorkProject(id: "pd", name: "D"), at: 950),
            topic("e", project: nil, at: 5000, ask: true),
        ])])
        #expect(s.map(\.name) == ["C", "D", "A", "B", WorkBoard.noProjectName])
    }

    @Test func twoComputersShareASectionButNeverATopic() {
        let s = WorkBoard.home([snap("mac1", [topic("same")]), snap("mac2", [topic("same", ask: true), topic("other", project: proj2)])])
        #expect(s.map(\.name) == ["Harbour", "Site"])
        #expect(s[0].entries.count == 2)
        #expect(Set(s[0].entries.map(\.id)) == ["mac1|same", "mac2|same"])
    }

    @Test func notShownSumsEveryComputer() {
        let n = WorkBoard.notShown([
            snap("a", [], counts: WorkCounts(agentRunsWithoutYou: 5, smallChats: 2)),
            snap("b", [], counts: WorkCounts(agentRunsWithoutYou: 7, smallChats: 1)),
        ])
        #expect(n == WorkNotShown(agentRuns: 12, smallChats: 3))
        #expect(WorkBoard.notShown([snap("a", [])]) == nil)
    }

    @Test func projectPageGroupsAtTheThreeDayBoundary() {
        let page = WorkBoard.project("p1", [snap("c", [
            topic("y", at: ago(30), ask: true),
            topic("r1", at: ago(2.9)), topic("r2", at: ago(0.1)),
            topic("e1", at: ago(3)), topic("e2", at: ago(40)),
            topic("stale", at: ago(1), stale: "old?"),
            topic("x", project: proj2),
        ])], now: now)
        #expect(page.name == "Harbour" && page.total == 6)
        #expect(page.groups.map(\.title) == ["Your turn", "Last 3 days", "Earlier · 2"])
        #expect(page.groups[0].entries.map(\.topic.id) == ["y"])
        #expect(page.groups[1].entries.map(\.topic.id) == ["r2", "stale", "r1"])
        #expect(page.groups[2].entries.map(\.topic.id) == ["e1", "e2"])
    }

    @Test func aSearchLeavesOneMatchingGroupAcrossTitleAskAndProject() {
        let topics = [
            WorkTopic(id: "t", title: "Tide table", project: proj, updatedAt: ago(5)),
            WorkTopic(id: "a", title: "Other", project: proj, ask: .init(text: "Ship the TIDE fix?", entryId: "e", chat: "a"), updatedAt: ago(9)),
            WorkTopic(id: "n", title: "Nothing", project: proj, updatedAt: ago(1)),
        ]
        let page = WorkBoard.project("p1", [snap("c", topics)], now: now, query: " tide ")
        #expect(page.groups.map(\.title) == ["Topics matching “tide”"])
        #expect(page.groups[0].entries.map(\.topic.id) == ["a", "t"])
        let none = WorkBoard.project("p1", [snap("c", topics)], now: now, query: "zzz")
        #expect(none.groups.isEmpty && none.total == 3)
    }

    @Test func aPageShowsTwelveRowsAndEachPressAddsTwelveMore() {
        let topics = (0..<30).map { topic("t\($0)", at: nowMs - Int64($0) * 1000) }
        let full = WorkBoard.project("p1", [snap("c", topics)], now: now)
        #expect(full.shown == 30)
        #expect(full.limited(WorkBoard.pageSize).shown == 12)
        #expect(full.limited(2 * WorkBoard.pageSize).shown == 24)
        #expect(full.limited(3 * WorkBoard.pageSize).shown == 30)
    }

    @Test func paginationCutsAcrossGroupsInOrderAndKeepsTheirTitles() {
        let topics = [topic("y", at: ago(30), ask: true)] + (0..<5).map { topic("r\($0)", at: ago(0.1 + Double($0) / 100)) }
            + (0..<4).map { topic("e\($0)", at: ago(10 + Double($0))) }
        let page = WorkBoard.project("p1", [snap("c", topics)], now: now).limited(7)
        #expect(page.groups.map(\.title) == ["Your turn", "Last 3 days", "Earlier · 4"])
        #expect(page.groups.map { $0.entries.count } == [1, 5, 1])
        #expect(page.shown == 7)
    }

    @Test func emptyGroupsAreHidden() {
        let page = WorkBoard.project("p1", [snap("c", [topic("y", ask: true)])], now: now)
        #expect(page.groups.map(\.title) == ["Your turn"])
    }

    @Test func theNoProjectPageHoldsTopicsWithoutAProject() {
        let page = WorkBoard.project("", [snap("c", [topic("n", project: nil), topic("p")])], now: now)
        #expect(page.name == WorkBoard.noProjectName)
        #expect(page.groups.flatMap(\.entries).map(\.topic.id) == ["n"])
    }

    @Test func shortTimes() {
        #expect(WorkTime.ago(nowMs - 30_000, now: now) == "now")
        #expect(WorkTime.ago(nowMs - 40 * 60_000, now: now) == "40m")
        #expect(WorkTime.ago(nowMs - 3_600_000, now: now) == "1h")
        #expect(WorkTime.ago(ago(3), now: now) == "3d")
        #expect(WorkTime.ago(ago(28), now: now) == "4 wk")
    }
}

@Suite @MainActor struct WorkStoreTests {
    @Test func aReadFillsTheStore() async {
        let host = WorkHostStub()
        host.answers = [answer(5, topic("a"), counts: WorkCounts(agentRunsWithoutYou: 3, smallChats: 1))]
        let store = WorkStore(host: { host })
        await store.load()
        #expect(store.phase == .ready && store.items.keys.sorted() == ["a"] && store.counts.agentRunsWithoutYou == 3)
        #expect(store.items["a"]?.project?.id == "p1")
    }

    @Test func aStaleReadNeverBringsBackWhatANewerOneRemoved() {
        let store = WorkStore(host: { nil })
        store.apply(answer(10, topic("a"), topic("b")))
        store.apply(answer(12, topic("a")))
        store.apply(answer(11, topic("a"), topic("b")))
        #expect(store.items.keys.sorted() == ["a"] && store.floor == 12)
    }

    @Test func anEqualRevOnlyRefreshesWhatItLists() {
        let store = WorkStore(host: { nil })
        store.apply(answer(10, topic("a", at: 1), topic("b")))
        store.apply(answer(10, topic("a", at: 2, ask: true)))
        #expect(store.items["a"]?.isYourTurn == true && store.items["b"] != nil)
    }

    @Test func aNewerReadKeepsATopicCopyThatIsNewer() {
        let store = WorkStore(host: { nil })
        store.apply(answer(10, topic("a", at: 50, ask: true)))
        store.apply(answer(11, topic("a", at: 10)))
        #expect(store.items["a"]?.isYourTurn == true)
    }

    @Test func overlappingReadsDoNotDuplicateRows() async {
        let host = WorkHostStub()
        host.answers = [answer(5, topic("a"))]
        let store = WorkStore(host: { host })
        async let one: Void = store.load()
        async let two: Void = store.load()
        _ = await (one, two)
        #expect(store.items.count == 1)
    }

    @Test func aHostWithoutTheMethodNeedsAnUpdateWithNoRows() async {
        let host = WorkHostStub()
        host.error = NSError(domain: "t", code: 1, userInfo: [NSLocalizedDescriptionKey: "unknown method: workItems"])
        let store = WorkStore(host: { host })
        await store.load()
        #expect(store.phase == .needsUpdate && store.items.isEmpty)
    }

    @Test func aFailedReadKeepsWhatIsLoaded() async {
        let host = WorkHostStub()
        host.answers = [answer(5, topic("a"))]
        let store = WorkStore(host: { host })
        await store.load()
        host.error = NSError(domain: "t", code: 2, userInfo: [NSLocalizedDescriptionKey: "timed out"])
        await store.load()
        #expect(store.phase == .ready && store.items.count == 1)
    }

    @Test func twoComputersMergeIntoOneBoard() {
        let a = WorkStore(host: { nil }), b = WorkStore(host: { nil })
        a.apply(answer(3, topic("same", ask: true), counts: WorkCounts(agentRunsWithoutYou: 2, smallChats: 0)))
        b.apply(answer(9, topic("same"), counts: WorkCounts(agentRunsWithoutYou: 3, smallChats: 4)))
        let snaps = [
            WorkSnapshot(computerId: "a", topics: Array(a.items.values), counts: a.counts),
            WorkSnapshot(computerId: "b", topics: Array(b.items.values), counts: b.counts),
        ]
        let sections = WorkBoard.home(snaps)
        #expect(sections.count == 1 && sections[0].entries.count == 2)
        #expect(WorkBoard.notShown(snaps) == WorkNotShown(agentRuns: 5, smallChats: 4))
    }
}
