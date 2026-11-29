import Foundation
import Testing
@testable import KithKit

private let proj = WorkItem.Project(id: "p1", name: "Harbour")
private let proj2 = WorkItem.Project(id: "p2", name: "Site")
private let now = Date(timeIntervalSince1970: 2_000_000_000)
private let nowMs = Int64(2_000_000_000) * 1000
private func ago(_ days: Double) -> Int64 { nowMs - Int64(days * 86_400_000) }

private func item(_ id: String, _ state: WorkState, project: WorkItem.Project? = proj, at: Int64 = nowMs, doneAt: Int64? = nil) -> WorkItem {
    WorkItem(id: id, title: id, project: project, agents: ["a"], state: state, line: "l", updatedAt: at, doneAt: doneAt)
}

private func snap(_ computer: String, _ items: [WorkItem], week: [String: Int] = [:], earlier: [String: Int] = [:]) -> WorkSnapshot {
    WorkSnapshot(computerId: computer, items: items, doneThisWeek: week, earlier: earlier)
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

@Suite struct WorkItemDecodingTests {
    private func decode(_ json: String) throws -> WorkAnswer {
        try JSONDecoder().decode(WorkAnswer.self, from: Data(json.utf8))
    }

    @Test func aFullItemDecodes() throws {
        let a = try decode("""
        {"items":[{"id":"w1","title":"Tide","project":{"id":"p1","name":"Harbour"},"agents":["otto","mira"],"thumb":"https://x/y.png",
        "status":"open","state":"yourTurn","line":"Ship?","ask":{"entryId":"e1","chat":"mira","thread":"t1"},
        "waitingOn":null,"doneWord":null,"updatedAt":5,"doneAt":null}],"doneThisWeek":{"p1":2,"":1},"earlier":{"p1":9},"rev":7}
        """)
        #expect(a.rev == 7)
        #expect(a.doneThisWeek["p1"] == 2 && a.earlier["p1"] == 9)
        let w = a.items[0]
        #expect(w.state == .yourTurn && w.project?.name == "Harbour" && w.agents == ["otto", "mira"])
        #expect(w.ask?.chat == "mira" && w.ask?.thread == "t1" && w.thumb == "https://x/y.png")
    }

    @Test func anUnknownStateReadsAsQuietAndMissingFieldsAreFine() throws {
        let a = try decode(#"{"items":[{"id":"w1","title":"T","state":"sideways","updatedAt":1}],"rev":1}"#)
        #expect(a.items[0].state == .quiet)
        #expect(a.items[0].project == nil && a.items[0].ask == nil && a.items[0].agents.isEmpty)
        #expect(a.doneThisWeek.isEmpty)
    }

    @Test func aStoredDoneStatusFinishesTheItem() throws {
        let a = try decode(#"{"items":[{"id":"w1","title":"T","status":"done","state":"quiet"},{"id":"w2","title":"T","status":"dropped"}],"rev":1}"#)
        #expect(a.items.map(\.state) == [.done, .dropped])
    }

    @Test func oneBadItemCostsOnlyItself() throws {
        let a = try decode(#"{"items":[{"title":"no id"},{"id":"ok","title":"T"}],"rev":1}"#)
        #expect(a.items.map(\.id) == ["ok"])
    }
}

@Suite struct WorkBoardTests {
    @Test func homeListsOnlyYourTurnMovingWaitingInThatOrder() {
        let s = WorkBoard.home([snap("c", [item("q", .quiet), item("d", .done), item("w", .waiting), item("m", .moving), item("y", .yourTurn)])])
        #expect(s.count == 1)
        #expect(s[0].entries.map(\.item.id) == ["y", "m", "w"])
    }

    @Test func sectionsOrderYourTurnThenMovingThenNewestWithNoProjectLast() {
        let s = WorkBoard.home([snap("c", [
            item("a", .waiting, project: WorkItem.Project(id: "pa", name: "A"), at: 900),
            item("b", .moving, project: WorkItem.Project(id: "pb", name: "B"), at: 100),
            item("c", .yourTurn, project: WorkItem.Project(id: "pc", name: "C"), at: 50),
            item("d", .waiting, project: WorkItem.Project(id: "pd", name: "D"), at: 950),
            item("e", .yourTurn, project: nil, at: 5000),
        ])])
        #expect(s.map(\.name) == ["C", "B", "D", "A", WorkBoard.noProjectName])
    }

    @Test func aSectionWithOnlyFinishedItemsIsNotOnHome() {
        #expect(WorkBoard.home([snap("c", [item("q", .quiet), item("d", .done)])]).isEmpty)
    }

    @Test func twoComputersShareASectionButNeverAnItem() {
        let s = WorkBoard.home([snap("mac1", [item("same", .moving)]), snap("mac2", [item("same", .yourTurn), item("other", .waiting, project: proj2)])])
        #expect(s.map(\.name) == ["Harbour", "Site"])
        #expect(s[0].entries.count == 2)
        #expect(Set(s[0].entries.map(\.id)) == ["mac1|same", "mac2|same"])
    }

    @Test func doneThisWeekSumsEveryComputerAndProject() {
        #expect(WorkBoard.doneThisWeek([snap("a", [], week: ["p1": 2, "": 1]), snap("b", [], week: ["p1": 4])]) == 7)
    }

    @Test func projectPageGroupsInOrderAndHidesEmptyOnes() {
        let page = WorkBoard.project("p1", [snap("c", [
            item("y", .yourTurn), item("m", .moving), item("w", .waiting), item("q", .quiet),
            item("d1", .done, at: ago(2), doneAt: ago(2)),
            item("d2", .dropped, at: ago(10), doneAt: ago(10)),
            item("d3", .done, at: ago(40), doneAt: ago(40)),
            item("x", .moving, project: proj2),
        ], earlier: ["p1": 12])], now: now)
        #expect(page.name == "Harbour" && page.earlier == 12)
        #expect(page.groups.map(\.title) == ["Your turn", "Moving", "Waiting", "Quiet", "Done this week", "Done this month"])
        #expect(page.groups[4].entries.map(\.item.id) == ["d1"])
        #expect(page.groups[5].entries.map(\.item.id) == ["d2"])
        let empty = WorkBoard.project("p1", [snap("c", [item("y", .yourTurn)])], now: now)
        #expect(empty.groups.map(\.title) == ["Your turn"] && empty.earlier == 0)
    }

    @Test func theNoProjectPageHoldsItemsWithoutAProject() {
        let page = WorkBoard.project("", [snap("c", [item("n", .moving, project: nil), item("p", .moving)])], now: now)
        #expect(page.name == WorkBoard.noProjectName)
        #expect(page.groups.flatMap(\.entries).map(\.item.id) == ["n"])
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
    private func answer(_ rev: Int64, _ items: WorkItem..., week: [String: Int] = [:]) -> WorkAnswer {
        WorkAnswer(items: items, doneThisWeek: week, earlier: [:], rev: rev)
    }

    @Test func aReadFillsTheStore() async {
        let host = WorkHostStub()
        host.answers = [answer(5, item("a", .moving), week: ["p1": 2])]
        let store = WorkStore(host: { host })
        await store.load()
        #expect(store.phase == .ready && store.items.keys.sorted() == ["a"] && store.doneThisWeek["p1"] == 2)
    }

    @Test func aStaleReadNeverBringsBackWhatANewerOneRemoved() {
        let store = WorkStore(host: { nil })
        store.apply(answer(10, item("a", .moving), item("b", .moving)))
        store.apply(answer(12, item("a", .moving)))
        store.apply(answer(11, item("a", .moving), item("b", .moving)))
        #expect(store.items.keys.sorted() == ["a"] && store.floor == 12)
    }

    @Test func anEqualRevOnlyRefreshesWhatItLists() {
        let store = WorkStore(host: { nil })
        store.apply(answer(10, item("a", .moving, at: 1), item("b", .moving)))
        store.apply(answer(10, item("a", .yourTurn, at: 2)))
        #expect(store.items["a"]?.state == .yourTurn && store.items["b"] != nil)
    }

    @Test func aNewerReadKeepsAnItemCopyThatIsNewer() {
        let store = WorkStore(host: { nil })
        store.apply(answer(10, item("a", .yourTurn, at: 50)))
        store.apply(answer(11, item("a", .moving, at: 10)))
        #expect(store.items["a"]?.state == .yourTurn)
    }

    @Test func overlappingReadsDoNotDuplicateRows() async {
        let host = WorkHostStub()
        host.answers = [answer(5, item("a", .moving))]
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
        host.answers = [answer(5, item("a", .moving))]
        let store = WorkStore(host: { host })
        await store.load()
        host.error = NSError(domain: "t", code: 2, userInfo: [NSLocalizedDescriptionKey: "timed out"])
        await store.load()
        #expect(store.phase == .ready && store.items.count == 1)
    }

    @Test func twoComputersMergeIntoOneBoard() {
        let a = WorkStore(host: { nil }), b = WorkStore(host: { nil })
        a.apply(answer(3, item("same", .yourTurn)))
        b.apply(answer(9, item("same", .moving)))
        let sections = WorkBoard.home([
            WorkSnapshot(computerId: "a", items: Array(a.items.values)),
            WorkSnapshot(computerId: "b", items: Array(b.items.values)),
        ])
        #expect(sections.count == 1 && sections[0].entries.count == 2)
    }
}
