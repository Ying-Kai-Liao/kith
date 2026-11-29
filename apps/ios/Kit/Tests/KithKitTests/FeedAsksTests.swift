import Foundation
import Testing
@testable import KithKit

/// The Feed's "your turn" list: the merge rules of design feed-your-turn.md section 2.

private final class AsksHost: FeedHost, @unchecked Sendable {
    var answers: [FeedAsksAnswer] = []
    var error: Error?
    var calls = 0

    func feedAsks() async throws -> FeedAsksAnswer {
        calls += 1
        if let error { throw error }
        return answers[min(calls, answers.count) - 1]
    }
    func feed(before: Int64?, limit: Int64?) async throws -> HostContract.Feed { .init(posts: []) }
    func likePost(id: String, liked: Bool) async throws -> HostContract.Post { throw NSError(domain: "t", code: 1) }
    func hidePost(id: String, hidden: Bool) async throws -> HostContract.Post { throw NSError(domain: "t", code: 1) }
    func stories() async throws -> [HostContract.Story] { [] }
    func feedRoute(text: String) async throws -> HostContract.FeedRoute { throw NSError(domain: "t", code: 1) }
    func sendText(botId: String, threadId: String?, text: String, clientNonce: String) async throws {}
    func shotBytes(entryId: String, file: SharedFile) async -> Data? { nil }
}

private func ask(_ id: String, rev: Int64, status: String = "pending", approver: String? = nil, chat: String = "a", at: Int64 = 1) -> Entry {
    var data = EntryData(status: status)
    data.approver = approver
    return Entry(id: id, seq: at, botId: chat, rev: rev, kind: "permission", turn: 1, data: data, createdAt: at, updatedAt: at)
}

private func answer(_ rev: Int64, _ asks: Entry...) -> FeedAsksAnswer { .init(asks: asks, rev: rev, more: 0) }

@MainActor private func store(_ host: AsksHost) -> FeedStore { FeedStore(host: { host }, chats: { [] }) }

@Suite @MainActor struct FeedAsksTests {
    @Test func aReadShowsTheListOldestFirst() async {
        let host = AsksHost()
        host.answers = [answer(10, ask("b", rev: 4, at: 20), ask("a", rev: 3, at: 10))]
        let s = store(host)
        await s.loadAsks()
        #expect(s.openAsks.map(\.id) == ["a", "b"])
    }

    @Test func aStaleAnswerIsIgnored() async {
        let host = AsksHost()
        host.answers = [answer(10), answer(8, ask("x", rev: 3))]
        let s = store(host)
        await s.loadAsks()
        await s.loadAsks()
        #expect(s.openAsks.isEmpty, "a read at rev 8 is older than the one at 10")
    }

    @Test func anEventBeforeAnAnswerIsNotUndoneByIt() async {
        let host = AsksHost()
        // The read was taken at rev 5, before the ask the event brought (rev 7) existed.
        host.answers = [answer(5)]
        let s = store(host)
        s.askEvent(ask("x", rev: 7))
        await s.loadAsks()
        #expect(s.openAsks.map(\.id) == ["x"])
    }

    @Test func anAnswerReadBeforeACloseDoesNotBringTheAskBack() async {
        let host = AsksHost()
        host.answers = [answer(6, ask("x", rev: 5))]
        let s = store(host)
        s.askEvent(ask("x", rev: 5))
        s.askEvent(ask("x", rev: 7, status: "answered"))
        #expect(s.openAsks.isEmpty)
        await s.loadAsks()
        #expect(s.openAsks.isEmpty, "the read at 6 is older than the close at 7")
    }

    @Test func anAnswerNewerThanAnAskWithoutItClosesIt() async {
        let host = AsksHost()
        host.answers = [answer(9)]
        let s = store(host)
        s.askEvent(ask("x", rev: 5))
        await s.loadAsks()
        #expect(s.openAsks.isEmpty, "read at 9, x not listed: it closed meanwhile")
    }

    @Test func anOlderEventIsIgnored() {
        let s = store(AsksHost())
        s.askEvent(ask("x", rev: 7, status: "answered"))
        s.askEvent(ask("x", rev: 5))
        #expect(s.openAsks.isEmpty)
    }

    @Test func aCloseAtTheFloorIsNotNewerButOneAboveIs() async {
        let host = AsksHost()
        host.answers = [answer(10), answer(12, ask("x", rev: 11))]
        let s = store(host)
        await s.loadAsks()
        await s.loadAsks()
        #expect(s.openAsks.map(\.id) == ["x"])
        // Pruned once at or below the floor: an event at the floor can't change it.
        s.askEvent(ask("x", rev: 12, status: "answered"))
        #expect(s.openAsks.isEmpty == false)
        s.askEvent(ask("x", rev: 13, status: "answered"))
        #expect(s.openAsks.isEmpty)
        #expect(s.known["x"] == 13)
    }

    @Test func aMembersCardAndAnAnsweredCardAreNeverShown() {
        let s = store(AsksHost())
        s.askEvent(ask("m", rev: 3, approver: "member"))
        s.askEvent(ask("o", rev: 3, approver: "owner"))
        s.askEvent(ask("d", rev: 3, status: "cancelled"))
        #expect(s.openAsks.map(\.id) == ["o"])
    }

    @Test func droppingAChatRemovesItsAsks() {
        let s = store(AsksHost())
        s.askEvent(ask("a1", rev: 3, chat: "a"))
        s.askEvent(ask("b1", rev: 3, chat: "b"))
        s.dropAsks(chat: "a")
        #expect(s.openAsks.map(\.id) == ["b1"])
    }

    @Test func aHostWithoutFeedAsksLeavesTheSectionOutQuietly() async {
        let host = AsksHost()
        host.error = NSError(domain: "t", code: 2, userInfo: [NSLocalizedDescriptionKey: "unknown method feedAsks"])
        let s = store(host)
        s.askEvent(ask("x", rev: 3))
        await s.loadAsks()
        #expect(s.openAsks.isEmpty && s.asksUnsupported && s.notice == nil)
    }

    @Test func aFailedReadKeepsTheList() async {
        let host = AsksHost()
        host.error = NSError(domain: "t", code: 3, userInfo: [NSLocalizedDescriptionKey: "offline"])
        let s = store(host)
        s.askEvent(ask("x", rev: 3))
        await s.loadAsks()
        #expect(s.openAsks.map(\.id) == ["x"] && !s.asksUnsupported)
    }

    @Test func aResetForgetsEverythingIncludingTheFloor() async {
        let host = AsksHost()
        host.answers = [answer(50), answer(4, ask("x", rev: 3))]
        let s = store(host)
        await s.loadAsks()
        s.resetAsks()
        await s.loadAsks()
        #expect(s.openAsks.map(\.id) == ["x"])
    }
}
