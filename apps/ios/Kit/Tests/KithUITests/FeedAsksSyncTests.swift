import Foundation
import Testing
@testable import KithKit
@testable import KithUI

/// The store hands permission events to the Feed before the chat's window filter (design feed-your-turn.md section 2).

private func permission(_ id: String, chat: String = "a", seq: Int64, rev: Int64, status: String = "pending") -> String {
    #"{"type":"entry","entry":{"id":"\#(id)","seq":\#(seq),"botId":"\#(chat)","rev":\#(rev),"kind":"permission","turn":1,"data":{"status":"\#(status)","title":"swift test","options":[{"optionId":"y","name":"Allow once","kind":"allow_once"},{"optionId":"n","name":"Deny","kind":"reject_once"}]},"createdAt":1,"updatedAt":1}}"#
}

@MainActor private func openStore(_ fake: FakeRemote) async -> BotStore? {
    let (storage, _) = context()
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { fake }
    store.setActive(true)
    guard await until({ await fake.subscribed }) else { return nil }
    await fake.emit(#"{"type":"hello","hostId":"h1","rev":9}"#)
    await fake.emit(#"{"type":"bot","bot":{"id":"a","name":"A","rev":1,"lastAt":1}}"#)
    guard await until({ store.bots["a"] != nil }) else { return nil }
    return store
}

@MainActor @Test func aPermissionEventReachesTheFeed() async throws {
    let fake = FakeRemote(.ready(.relay))
    let store = try #require(await openStore(fake))
    defer { store.retire() }
    await fake.emit(permission("p1", seq: 5, rev: 10))
    #expect(await until { store.feed.openAsks.map(\.id) == ["p1"] })
    await fake.emit(permission("p1", seq: 5, rev: 11, status: "answered"))
    #expect(await until { store.feed.openAsks.isEmpty })
}

@MainActor @Test func aCloseOutsideTheChatWindowStillRemovesTheAsk() async throws {
    let fake = FakeRemote(.ready(.relay))
    let store = try #require(await openStore(fake))
    defer { store.retire() }
    await fake.emit(permission("p1", seq: 5, rev: 10))
    #expect(await until { store.feed.openAsks.count == 1 })
    // The chat's window starts above this entry and the mirror doesn't hold it: the chat drops its close event.
    store.windowFloors["a"] = 100
    store.entries["a"] = nil
    await fake.emit(permission("p1", seq: 5, rev: 11, status: "answered"))
    #expect(await until { store.feed.openAsks.isEmpty })
    #expect(store.entries["a"]?.contains { $0.id == "p1" } != true, "the chat window itself stayed as it was")
}

@MainActor @Test func aDeletedChatTakesItsAsksWithIt() async throws {
    let fake = FakeRemote(.ready(.relay))
    let store = try #require(await openStore(fake))
    defer { store.retire() }
    await fake.emit(permission("p1", seq: 5, rev: 10))
    #expect(await until { store.feed.openAsks.count == 1 })
    await fake.emit(#"{"type":"bot","bot":{"id":"a","rev":12,"deleted":true}}"#)
    #expect(await until { store.feed.openAsks.isEmpty })
}
