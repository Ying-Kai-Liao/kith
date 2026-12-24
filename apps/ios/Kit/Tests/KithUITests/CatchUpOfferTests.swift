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

private func run(_ range: ClosedRange<Int64>) -> [Entry] { range.map { entry($0) } }

@Test func nineNewMessagesShowNoLineAndTenDo() {
    #expect(CatchUpLogic.offer(entries: run(1...19), point: 10, canLoadOlder: false) == nil)
    let offer = CatchUpLogic.offer(entries: run(1...20), point: 10, canLoadOlder: false)
    #expect(offer?.count == 10)
    #expect(offer?.label == "10 new messages")
    #expect(offer?.after == 10)
}

@Test func noStoredPointMeansNoOffer() {
    #expect(CatchUpLogic.offer(entries: run(1...50), point: nil, canLoadOlder: false) == nil)
}

@Test func onlyUserAndFinalAgentLinesInTheMainChatCount() {
    var rows = run(1...5)
    rows += (6...20).map { entry($0, "thought") }
    rows += (21...30).map { entry($0, "agent", final: false) }
    rows += (31...40).map { entry($0, thread: "t") }
    rows += (41...50).map { entry($0, aside: true) }
    #expect(CatchUpLogic.offer(entries: rows, point: 0, canLoadOlder: false) == nil)
    rows += (51...55).map { entry($0, "agent", final: true) }
    #expect(CatchUpLogic.offer(entries: rows, point: 0, canLoadOlder: false)?.count == 10)
}

@Test func aThreadRootCountsAsMainChat() {
    // A root has no threadId; only its replies do.
    let rows = (1...10).map { entry($0) } + (11...20).map { entry($0, thread: "e1") }
    #expect(CatchUpLogic.offer(entries: rows, point: 0, canLoadOlder: false)?.count == 10)
}

@Test func historyThatDoesNotReachThePointShowsAHundredPlus() {
    // The newest 100 are loaded and the point is older than all of them.
    let offer = CatchUpLogic.offer(entries: run(201...300), point: 50, canLoadOlder: true)
    #expect(offer?.plus == true)
    #expect(offer?.label == "100+ new messages")
    #expect(CatchUpLogic.writingLine(count: 100, plus: true) == "Catching up on 100+ messages\u{2026}")
    // Once the history reaches the point, or is complete, the count is exact.
    #expect(CatchUpLogic.offer(entries: run(50...150), point: 50, canLoadOlder: true)?.plus == false)
    #expect(CatchUpLogic.offer(entries: run(201...300), point: 50, canLoadOlder: false)?.plus == false)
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
    session.load(key: first)
    #expect(session.point(forKey: first) == nil)
    session.save(key: first, newest: 40)
    session.save(key: first, newest: 30) // never moves back
    session.load(key: first)
    #expect(session.point(forKey: first) == 40)
    // Removed and added back: a new stay, so no point and no offer.
    let second = CatchUpLogic.key(room: "room", stay: 2)
    session.load(key: second)
    #expect(session.point(forKey: second) == nil)
    #expect(session.point(forKey: first) == nil)
}

@MainActor @Test func aSecondTapWhileWritingIsIgnoredAndTheSummaryLands() async throws {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k")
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
    try await Task.sleep(for: .milliseconds(300))
    #expect(calls == 1)
    #expect(session.phase == .done(text: "Ben waits for a yes.", total: 23))
}

@MainActor @Test func aFailureShowsOnePlainLineAndUsageLimitStaysVerbatim() async throws {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k")
    let offer = CatchUpLogic.Offer(count: 12, plus: false, after: 1)
    session.start(offer) { _ in throw HostError.http(500, "no agent in this room") }
    try await Task.sleep(for: .milliseconds(100))
    #expect(session.phase == .failed("Couldn\u{2019}t catch up."))
    session.start(offer) { _ in throw HostError.http(402, "Over your usage limit.") }
    try await Task.sleep(for: .milliseconds(100))
    #expect(session.phase == .failed("Over your usage limit."))
}

@MainActor @Test func emptyTextDropsTheOfferAndAResultAfterLeavingIsDropped() async throws {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k")
    let offer = CatchUpLogic.Offer(count: 12, plus: false, after: 1)
    session.start(offer) { _ in HostContract.CatchUp(text: "  ", used: 0, total: 12) }
    try await Task.sleep(for: .milliseconds(100))
    #expect(session.phase == .dropped)
    session.load(key: "k2")
    session.start(offer) { _ in
        try await Task.sleep(for: .milliseconds(80))
        return HostContract.CatchUp(text: "late", used: 1, total: 12)
    }
    session.leave()
    try await Task.sleep(for: .milliseconds(250))
    #expect(session.phase == .idle)
}
