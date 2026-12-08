import Foundation
import Testing
import UIKit
@testable import KithKit
@testable import KithUI

private func entry(_ id: String, seq: Int64, at ms: Int64, kind: String = "agent", thread: String? = nil) -> Entry {
    var data = EntryData()
    data.final = true
    return Entry(id: id, seq: seq, botId: "b", threadId: thread, rev: 1, kind: kind, turn: 0, data: data, createdAt: ms, updatedAt: ms)
}

/// A chat whose older pages arrive 10 at a time, newest page first.
@MainActor private final class Pages {
    var held: [Entry]
    var older: [[Entry]]
    var threadLoads: [String] = []
    var synced = true
    init(held: [Entry], older: [[Entry]]) {
        self.held = held
        self.older = older
    }
    var canLoad: Bool { !older.isEmpty }
    func loadOlder() async { if !older.isEmpty { held += older.removeFirst() } }
    func run(_ focus: BotStore.FocusEntry, limit: Duration = .seconds(2)) async -> FocusJump.Outcome {
        await FocusJump.run(focus, entries: { self.held }, canLoadOlder: { self.canLoad }, ready: { self.synced },
                            loadOlder: { await self.loadOlder() }, loadThread: { self.threadLoads.append($0) }, limit: limit)
    }
}

@MainActor @Test func focusOnALoadedEntryLoadsNothing() async {
    let pages = Pages(held: [entry("e1", seq: 5, at: 5_000)], older: [[entry("e0", seq: 1, at: 1_000)]])
    #expect(await pages.run(.init(chat: "b", entry: "e1")) == .found("e1"))
    #expect(pages.canLoad)
}

@MainActor @Test func focusOnAnEntryNeedingOlderPagesPagesUntilFound() async {
    let older = (0..<4).map { page in [entry("p\(page)", seq: Int64(10 - page), at: Int64(10_000 - page))] }
    let pages = Pages(held: [entry("new", seq: 20, at: 20_000)], older: older)
    #expect(await pages.run(.init(chat: "b", entry: "p2")) == .found("p2"))
    #expect(pages.older.count == 1)
}

@MainActor @Test func aGoneEntryIsGoneAfterFivePages() async {
    let older = (0..<9).map { [entry("p\($0)", seq: Int64(10 - $0), at: Int64(10_000 - $0))] }
    let pages = Pages(held: [entry("new", seq: 20, at: 20_000)], older: older)
    #expect(await pages.run(.init(chat: "b", entry: "nope")) == .gone)
    #expect(pages.older.count == 4)
}

@MainActor @Test func aGoneEntryInACompleteChatIsGoneAtOnce() async {
    let pages = Pages(held: [entry("new", seq: 20, at: 20_000)], older: [])
    #expect(await pages.run(.init(chat: "b", entry: "nope")) == .gone)
}

@MainActor @Test func aChatThatNeverSyncsGivesUpAtTheTimeLimit() async {
    let pages = Pages(held: [], older: [])
    pages.synced = false
    #expect(await pages.run(.init(chat: "b", entry: "e1"), limit: .milliseconds(250)) == .gone)
}

@MainActor @Test func aThreadRepliesAreFetchedOnceBeforePaging() async {
    let pages = Pages(held: [entry("root", seq: 5, at: 5_000)], older: [])
    #expect(await pages.run(.init(chat: "b", entry: "reply", thread: "root")) == .gone)
    #expect(pages.threadLoads == ["root"])
}

@Test func noEntryLandsOnTheAgentsFirstMessageAtOrAfterFactAt() {
    let held = [entry("a", seq: 1, at: 1_000), entry("u", seq: 2, at: 2_000, kind: "user"), entry("b", seq: 3, at: 3_000), entry("c", seq: 4, at: 4_000)]
    let focus = BotStore.FocusEntry(chat: "b", entry: nil, factAt: Date(timeIntervalSince1970: 1.5))
    #expect(FocusJump.target(focus, in: held, allHeld: false) == "b")
}

@Test func noEntryWaitsForOlderPagesWhileTheChatDoesNotReachBackToFactAt() {
    let held = [entry("c", seq: 4, at: 4_000)]
    let focus = BotStore.FocusEntry(chat: "b", entry: nil, factAt: Date(timeIntervalSince1970: 1))
    #expect(FocusJump.target(focus, in: held, allHeld: false) == nil)
    #expect(FocusJump.target(focus, in: held, allHeld: true) == "c")
}

@MainActor @Test func noEntryAndNoTimeHasNothingToLandOn() async {
    let pages = Pages(held: [entry("a", seq: 1, at: 1_000)], older: [])
    #expect(await pages.run(.init(chat: "b", entry: nil)) == .none)
}

@MainActor @Test func aNewFocusCancelsTheOneStillPaging() async {
    let older = (0..<4).map { [entry("p\($0)", seq: Int64(10 - $0), at: Int64(10_000 - $0))] }
    let pages = Pages(held: [entry("new", seq: 20, at: 20_000)], older: older)
    let first = Task { await pages.run(.init(chat: "b", entry: "nope")) }
    first.cancel()
    #expect(await first.value == .none)
}

@MainActor @Test func focusWhileTheChatIsAlreadyOpenIsReadAfterTheLastOneSettled() {
    let suite = "FocusJumpTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: Computer(id: "focus", name: "Test", signKey: ""), storage: storage) { throw HostError.unreachable }
    defer { store.retire() }
    store.focusEntry = .init(chat: "b", entry: "e1")
    store.focusEntry = nil
    store.jump(chat: "b", entry: "e1")
    #expect(store.focusEntry == .init(chat: "b", entry: "e1"))
    store.jump(chat: "b", entry: nil, thread: "root")
    #expect(store.pendingThread == PendingThread(chat: "b", root: "root"))
    #expect(!store.canOpen(chat: "removed"))
}

@MainActor @Test func theFlashIsAnInkWashInLightAndWhiteInDarkNeverTheTint() {
    let view = UIView(frame: CGRect(x: 0, y: 0, width: 300, height: 60))
    view.flash()
    let wash = view.subviews[0]
    #expect(wash.layer.cornerRadius == 12)
    #expect(wash.frame.width == 284)
    func alpha(_ style: UIUserInterfaceStyle) -> CGFloat {
        var a: CGFloat = 0
        wash.backgroundColor?.resolvedColor(with: UITraitCollection(userInterfaceStyle: style)).getRed(nil, green: nil, blue: nil, alpha: &a)
        return a
    }
    #expect(abs(alpha(.light) - 0.08) < 0.001)
    #expect(abs(alpha(.dark) - 0.14) < 0.001)
}
