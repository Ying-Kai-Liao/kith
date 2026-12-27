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

/// Holds a stubbed host call until the test opens it: no timing, the call finishes exactly when the test says so.
@MainActor private final class Gate {
    private var continuation: CheckedContinuation<Void, Never>?
    private var opened = false

    func wait() async {
        if opened { return }
        await withCheckedContinuation { continuation = $0 }
    }

    func open() {
        opened = true
        continuation?.resume()
        continuation = nil
    }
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
    session.load(key: first, newest: nil, current: false)
    #expect(session.point(forKey: first) == nil)
    session.save(key: first, newest: 40)
    session.save(key: first, newest: 30) // never moves back
    session.load(key: first, newest: nil, current: false)
    #expect(session.point(forKey: first) == 40)
    // Removed and added back: a new stay, so no point and no offer.
    let second = CatchUpLogic.key(room: "room", stay: 2)
    session.load(key: second, newest: nil, current: false)
    #expect(session.point(forKey: second) == nil)
    #expect(session.point(forKey: first) == nil)
}

@MainActor @Test func aSecondTapWhileWritingIsIgnoredAndTheSummaryLands() async throws {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k", newest: nil, current: true)
    let offer = CatchUpLogic.Offer(count: 23, plus: false, after: 7)
    var calls = 0
    let gate = Gate()
    let call: @MainActor (Int64) async throws -> HostContract.CatchUp = { after in
        calls += 1
        #expect(after == 7)
        await gate.wait()
        return HostContract.CatchUp(text: "Ben waits for a yes.", used: 23, total: 23)
    }
    session.start(offer, call: call)
    session.start(offer, call: call)
    #expect(session.busy)
    gate.open()
    await session.running?.value
    #expect(calls == 1)
    #expect(session.phase == .done(text: "Ben waits for a yes.", used: 23, total: 23))
}

@MainActor @Test func aFailureShowsOnePlainLineAndUsageLimitStaysVerbatim() async throws {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k", newest: nil, current: true)
    let offer = CatchUpLogic.Offer(count: 12, plus: false, after: 1)
    session.start(offer) { _ in throw HostError.http(500, "no agent in this room") }
    await session.running?.value
    #expect(session.phase == .failed("Couldn\u{2019}t catch up."))
    session.start(offer) { _ in throw HostError.http(402, "Over your usage limit.") }
    await session.running?.value
    #expect(session.phase == .failed("Over your usage limit."))
}

@MainActor @Test func emptyTextDropsTheOfferAndAResultAfterLeavingIsDropped() async throws {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k", newest: nil, current: true)
    let offer = CatchUpLogic.Offer(count: 12, plus: false, after: 1)
    session.start(offer) { _ in HostContract.CatchUp(text: "  ", used: 0, total: 12) }
    await session.running?.value
    #expect(session.phase == .dropped)
    session.load(key: "k2", newest: nil, current: true)
    let gate = Gate()
    session.start(offer) { _ in
        await gate.wait()
        return HostContract.CatchUp(text: "late", used: 1, total: 12)
    }
    session.leave()
    gate.open()
    await session.running?.value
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

@MainActor @Test func theFirstReadFromTheHostSetsTheCeilingOnce() {
    let session = CatchUpSession(defaults: UserDefaults(suiteName: "catchup-\(UUID().uuidString)")!)
    session.load(key: "k", newest: nil, current: true)
    session.settle(newest: 30)
    session.settle(newest: 45)
    #expect(session.ceiling == 30)
    session.load(key: "k", newest: 45, current: true) // back from the foreground
    #expect(session.ceiling == 45)
}

private func entryJSON(_ seq: Int) -> String {
    #"{"id":"e\#(seq)","seq":\#(seq),"botId":"room","rev":\#(seq),"kind":"user","turn":1,"data":{"text":"m"},"createdAt":1,"updatedAt":1}"#
}

/// The reader last saw seq 5; 12 more came while they were away, and the phone's cache still ends at 5.
@MainActor @Test func theOwnersCeilingWaitsForTheCatchUpAndNotTheCache() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { fake }
    defer { store.retire() }
    let session = CatchUpSession(defaults: UserDefaults(suiteName: suite)!)
    session.save(key: "k", newest: 5)
    var newest: Int64? { CatchUpLogic.newestSeq(store.allEntries("room")) }
    func offer() -> CatchUpLogic.Offer? {
        CatchUpLogic.offer(entries: store.allEntries("room"), point: session.point(forKey: "k"), ceiling: session.ceiling, canLoadOlder: false)
    }
    store.entries["room"] = run(1...5)
    session.load(key: "k", newest: newest, current: store.isCurrent("room"))
    #expect(session.ceiling == nil)

    store.setActive(true)
    #expect(await until { await fake.eventSince.count == 1 })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":17}"#)
    for seq in 6...17 { await fake.emit(#"{"type":"entry","entry":\#(entryJSON(seq))}"#) }
    #expect(await until { store.isCurrent("room") })
    session.settle(newest: newest)
    #expect(session.ceiling == 17)
    #expect(offer()?.count == 12)
    // Reopened on the live link: nothing to wait for.
    session.load(key: "k", newest: newest, current: store.isCurrent("room"))
    #expect(session.ceiling == 17)
    // Background and back: the mirror is old again until the next catch-up.
    store.setActive(false)
    #expect(!store.isCurrent("room") && store.caughtUp)
}

/// The link drops with the app in front, 12 messages arrive, and the reader opens the room before it is back.
@MainActor @Test func aLinkThatDropsInFrontLeavesTheCeilingToTheReconnect() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { fake }
    defer { store.retire() }
    let session = CatchUpSession(defaults: UserDefaults(suiteName: suite)!)
    session.save(key: "k", newest: 5)
    var newest: Int64? { CatchUpLogic.newestSeq(store.allEntries("room")) }
    store.setActive(true)
    #expect(await until { await fake.eventSince.count == 1 })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":5}"#)
    for seq in 1...5 { await fake.emit(#"{"type":"entry","entry":\#(entryJSON(seq))}"#) }
    #expect(await until { store.isCurrent("room") })

    await fake.set(.connecting)
    #expect(await until { !store.isCurrent("room") })
    session.load(key: "k", newest: newest, current: store.isCurrent("room"))
    #expect(session.ceiling == nil)

    await fake.set(.ready(.relay))
    #expect(await until { await fake.eventSince.count == 2 })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":17}"#)
    for seq in 6...17 { await fake.emit(#"{"type":"entry","entry":\#(entryJSON(seq))}"#) }
    #expect(await until { store.isCurrent("room") })
    session.settle(newest: newest)
    let offer = CatchUpLogic.offer(entries: store.allEntries("room"), point: session.point(forKey: "k"), ceiling: session.ceiling, canLoadOlder: false)
    #expect(offer?.count == 12)
}

@MainActor @Test func aStreamThatEndsIsNotCurrentWhileItWaitsToRetry() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { fake }
    defer { store.retire() }
    store.firstEventsRetry = 600 // the retry clears it too, and that is too late
    store.setActive(true)
    #expect(await until { await fake.eventSince.count == 1 })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":0}"#)
    #expect(await until { store.isCurrent("room") })
    await fake.endEvents()
    #expect(await until { !store.isCurrent("room") })
}

/// A batch still held when the link goes is applied, but it finishes a catch-up of a link that is no longer there.
@MainActor @Test(arguments: [true, false]) func aBatchAppliedAfterTheLinkWentDoesNotMakeItCurrent(linkDrops: Bool) async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { fake }
    defer { store.retire() }
    store.firstEventsRetry = 600 // the retry clears it too, and that is too late
    store.setActive(true)
    #expect(await until { await fake.eventSince.count == 1 })
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":3}"#)
    for seq in 1...3 { await fake.emit(#"{"type":"entry","entry":\#(entryJSON(seq))}"#) }
    #expect(await until { store.pendingEvents.count == 4 || store.caughtUp })
    if linkDrops { await fake.set(.connecting) } else { await fake.endEvents() }
    #expect(await until { store.caughtUp && !store.isCurrent("room") })
}

@MainActor @Test func aPersonsRoomIsCurrentOnlyOnceItWasRead() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    await fake.answer("history", #"{"entries":[\#((1...17).map(entryJSON).joined(separator: ","))]}"#)
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.eventSince.count == 1 })
    store.myRooms["room"] = HostContract.MyRoom(id: "room", name: "Demo", agents: [], ownerName: "Kai", stay: 1)
    #expect(store.roomReads["room"] == nil)
    await store.loadRoom("room")
    #expect(store.roomReads["room"] == 1)
    #expect(CatchUpLogic.newestSeq(store.allEntries("room")) == 17)
    // A read that failed says nothing about what the host has.
    await fake.fail("history", times: 1)
    await store.loadRoom("room")
    #expect(store.roomReads["room"] == 1)
}

@Test func theRuleCountsWhatTheSummaryUsed() {
    #expect(CatchUpLogic.ruleLabel(used: 40, total: 120) == "Catch-up \u{00B7} 40 messages")
    #expect(CatchUpLogic.ruleLabel(used: 0, total: 23) == "Catch-up \u{00B7} 23 messages")
}
