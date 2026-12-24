import Foundation
import Testing
@testable import KithKit
@testable import KithUI

// The group room's "Catch me up" line (designer group-catch-up): when it shows, what it counts, whose read point it uses.

private func entry(_ seq: Int64, _ kind: String = "user", thread: String? = nil, final: Bool? = nil, aside: Bool? = nil) -> Entry {
    var data = EntryData(text: "m\(seq)")
    data.final = final
    return Entry(id: "e\(seq)", seq: seq, botId: "room", threadId: thread, rev: seq, kind: kind, turn: seq, data: data, createdAt: seq, updatedAt: seq, aside: aside)
}

/// Polls until `done` holds (up to 10 s): a loaded simulator can take far longer than any fixed sleep.
@MainActor private func wait(_ done: @MainActor () -> Bool) async throws {
    let end = ContinuousClock.now + .seconds(10)
    while !done(), ContinuousClock.now < end { try await Task.sleep(for: .milliseconds(20)) }
}

private func run(_ range: ClosedRange<Int64>) -> [Entry] { range.map { entry($0) } }

@Test func nineNewMessagesShowNoLineAndTenDo() {
    #expect(CatchUpLogic.offer(entries: run(1...19), point: 10, ceiling: 1000, canLoadOlder: false) == nil)
    let offer = CatchUpLogic.offer(entries: run(1...20), point: 10, ceiling: 1000, canLoadOlder: false)
    #expect(offer?.count == 10)
    #expect(offer?.label == "10 new messages")
    #expect(offer?.after == 10)
}

@Test func noStoredPointMeansNoOffer() {
    #expect(CatchUpLogic.offer(entries: run(1...50), point: nil, ceiling: 1000, canLoadOlder: false) == nil)
}

@Test func onlyUserAndFinalAgentLinesInTheMainChatCount() {
    var rows = run(1...5)
    rows += (6...20).map { entry($0, "thought") }
    rows += (21...30).map { entry($0, "agent", final: false) }
    rows += (31...40).map { entry($0, thread: "t") }
    rows += (41...50).map { entry($0, aside: true) }
    #expect(CatchUpLogic.offer(entries: rows, point: 0, ceiling: 1000, canLoadOlder: false) == nil)
    rows += (51...55).map { entry($0, "agent", final: true) }
    #expect(CatchUpLogic.offer(entries: rows, point: 0, ceiling: 1000, canLoadOlder: false)?.count == 10)
}

@Test func aThreadRootCountsAsMainChat() {
    // A root has no threadId; only its replies do.
    let rows = (1...10).map { entry($0) } + (11...20).map { entry($0, thread: "e1") }
    #expect(CatchUpLogic.offer(entries: rows, point: 0, ceiling: 1000, canLoadOlder: false)?.count == 10)
}

@Test func historyThatDoesNotReachThePointShowsAHundredPlus() {
    // The newest 100 are loaded and the point is older than all of them.
    let offer = CatchUpLogic.offer(entries: run(201...300), point: 50, ceiling: 1000, canLoadOlder: true)
    #expect(offer?.plus == true)
    #expect(offer?.label == "100+ new messages")
    #expect(CatchUpLogic.writingLine(count: 100, plus: true) == "Catching up on 100+ messages\u{2026}")
    // Once the history reaches the point, or is complete, the count is exact.
    #expect(CatchUpLogic.offer(entries: run(50...150), point: 50, ceiling: 1000, canLoadOlder: true)?.plus == false)
    #expect(CatchUpLogic.offer(entries: run(201...300), point: 50, ceiling: 1000, canLoadOlder: false)?.plus == false)
}

@Test func theReadPointIsPerRoomAndPerStay() {
    #expect(CatchUpLogic.key(room: "a", stay: 1) != CatchUpLogic.key(room: "a", stay: 2))
    #expect(CatchUpLogic.key(room: "a", stay: 1) != CatchUpLogic.key(room: "b", stay: 1))
    #expect(CatchUpLogic.key(room: "a", stay: nil) != CatchUpLogic.key(room: "a", stay: 0))
}

@MainActor @Test func aNewStayHasNoPointAndAFirstVisitSavesOne() {
    let defaults = UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!
    let session = CatchUpSession(defaults: defaults)
    let first = CatchUpLogic.key(room: "room", stay: 1)
    session.load(key: first, newest: nil)
    #expect(session.point(forKey: first) == nil)
    session.save(key: first, newest: 40)
    session.save(key: first, newest: 30) // never moves back
    session.load(key: first, newest: nil)
    #expect(session.point(forKey: first) == 40)
    // Removed and added back: a new stay, so no point and no offer.
    let second = CatchUpLogic.key(room: "room", stay: 2)
    session.load(key: second, newest: nil)
    #expect(session.point(forKey: second) == nil)
    #expect(session.point(forKey: first) == nil)
}

@MainActor @Test func aSecondTapWhileWritingIsIgnoredAndTheSummaryLands() async throws {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k", newest: nil)
    let offer = CatchUpLogic.Offer(count: 23, plus: false, after: 7)
    var calls = 0
    let call: @MainActor (Int64) async throws -> HostContract.CatchUp = { after in
        calls += 1
        #expect(after == 7)
        try await Task.sleep(for: .milliseconds(50))
        return HostContract.CatchUp(text: "Ben waits for a yes.", used: 23, total: 23)
    }
    session.start(offer, call: call)
    session.start(offer, call: call)
    #expect(session.busy)
    try await wait { session.phase != .writing(count: 23, plus: false) }
    #expect(calls == 1)
    #expect(session.phase == .done(text: "Ben waits for a yes.", used: 23, total: 23))
}

@MainActor @Test func aFailureShowsOnePlainLineAndUsageLimitStaysVerbatim() async throws {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k", newest: nil)
    let offer = CatchUpLogic.Offer(count: 12, plus: false, after: 1)
    session.start(offer) { _ in throw HostError.http(500, "no agent in this room") }
    try await wait { session.phase != .writing(count: 12, plus: false) }
    #expect(session.phase == .failed("Couldn\u{2019}t catch up."))
    session.start(offer) { _ in throw HostError.http(402, "Over your usage limit.") }
    try await wait { session.phase == .failed("Over your usage limit.") }
    #expect(session.phase == .failed("Over your usage limit."))
}

@MainActor @Test func emptyTextDropsTheOfferAndAResultAfterLeavingIsDropped() async throws {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k", newest: nil)
    let offer = CatchUpLogic.Offer(count: 12, plus: false, after: 1)
    session.start(offer) { _ in HostContract.CatchUp(text: "  ", used: 0, total: 12) }
    try await wait { session.phase == .dropped }
    #expect(session.phase == .dropped)
    session.load(key: "k2", newest: nil)
    var answered = false
    session.start(offer) { _ in
        try await Task.sleep(for: .milliseconds(80))
        answered = true
        return HostContract.CatchUp(text: "late", used: 1, total: 12)
    }
    session.leave()
    try await wait { answered }
    // The task applies (or drops) its answer right after the call returns.
    for _ in 0..<20 { await Task.yield() }
    try await Task.sleep(for: .milliseconds(100))
    #expect(session.phase == .idle)
}

@Test func messagesThatArriveWhileTheRoomIsOpenNeverMakeTheOffer() {
    // Opened at seq 15: only 5 are new since point 10. Ten more arrive live; the ceiling keeps them out.
    let rows = run(1...25)
    #expect(CatchUpLogic.offer(entries: rows, point: 10, ceiling: 15, canLoadOlder: false) == nil)
    // Opened at 25: the same ten were already there.
    #expect(CatchUpLogic.offer(entries: rows, point: 10, ceiling: 25, canLoadOlder: false)?.count == 15)
    // No ceiling yet (history still loading): no offer.
    #expect(CatchUpLogic.offer(entries: rows, point: 10, ceiling: nil, canLoadOlder: false) == nil)
}

@MainActor @Test func theFirstPageToLandSetsTheCeilingOnce() {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k", newest: nil)
    session.settle(newest: 30)
    session.settle(newest: 45)
    #expect(session.ceiling == 30)
    session.load(key: "k", newest: 45) // back from the foreground
    #expect(session.ceiling == 45)
}

@Test func theRuleCountsWhatTheSummaryUsed() {
    #expect(CatchUpLogic.ruleLabel(used: 40, total: 120) == "Catch-up \u{00B7} 40 messages")
    #expect(CatchUpLogic.ruleLabel(used: 0, total: 23) == "Catch-up \u{00B7} 23 messages")
}
