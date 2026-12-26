import Foundation
import Testing
@testable import KithKit
@testable import KithUI

// A message the host holds (`data.send`) is sent again by the host's `retrySend`, once, and by nothing else.

private func held(_ id: String = "e1", nonce: String? = "n1", group: String = "g1", state: String = "notSent", rev: Int = 5) -> String {
    let nonce = nonce.map { #","clientNonce":"\#($0)""# } ?? ""
    return #"{"id":"\#(id)","seq":\#(id == "e1" ? 1 : 2),"botId":"b1","rev":\#(rev),"kind":"user","turn":1,"createdAt":1,"updatedAt":1,"data":{"text":"once more","status":"failed","send":{"state":"\#(state)","text":"This wasn't sent","group":"\#(group)"}\#(nonce)}}"#
}

private func row(_ status: String, rev: Int) -> String {
    #"{"id":"e1","seq":1,"botId":"b1","rev":\#(rev),"kind":"user","turn":1,"createdAt":1,"updatedAt":1,"data":{"text":"once more","status":"\#(status)","clientNonce":"n1"}}"#
}

private func event(_ entry: String) -> String { #"{"type":"entry","entry":\#(entry)}"# }

@MainActor
private func online(_ fake: FakeRemote, storage: SharedStore.Context, computer: Computer) async -> BotStore {
    let store = BotStore(computer: computer, storage: storage) { fake }
    await store.cacheReady()
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(#"{"type":"bot","bot":{"id":"b1","name":"Bot","rev":1,"lastAt":1}}"#)
    #expect(await until { store.connection == .online && store.bots["b1"] != nil })
    return store
}

@MainActor
private func withStore(member: Bool = false, _ body: @MainActor (BotStore, FakeRemote) async throws -> Void) async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    if member {
        await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"0.1.0","protocol":1,"minProtocol":1,"os":"macos","backends":[],"rev":0,"grantedAgents":[{"agent":"a","role":"guest"}]}"#)
    }
    let store = await online(fake, storage: storage, computer: randomComputer("Mac"))
    defer { store.retire() }
    if member { #expect(await until { !store.isOwner }) }
    try await body(store, fake)
}

@MainActor
private func put(_ json: String, in store: BotStore, _ fake: FakeRemote) async throws -> Entry {
    await fake.emit(event(json))
    let id = try JSONDecoder().decode(Entry.self, from: Data(json.utf8)).id
    #expect(await until { store.chat("b1").contains { $0.id == id } })
    return try #require(store.chat("b1").first { $0.id == id })
}

private func retries(_ fake: FakeRemote) async -> Int { await fake.calls.filter { $0 == "retrySend" }.count }

private func neverSent(_ fake: FakeRemote) async {
    #expect(await fake.sent.isEmpty)
    #expect(await fake.enqueued.isEmpty)
}

@Test func entryDataReadsTheHeldSend() throws {
    let unknown = try JSONDecoder().decode(Entry.self, from: Data(held(state: "somethingNew").utf8))
    #expect(unknown.data.send == EntryHeldSend(state: "somethingNew", text: "This wasn't sent", group: "g1"))
    #expect(try JSONDecoder().decode(Entry.self, from: JSONEncoder().encode(unknown)).data.send == unknown.data.send)
    #expect(try JSONDecoder().decode(Entry.self, from: Data(row("failed", rev: 1).utf8)).data.send == nil)
}

@Test(arguments: [#"{"group":"g1"}"#, #"{"text":"t"}"#, #"{"text":1,"group":"g1"}"#, #"{"text":"t","group":null}"#, #""held""#, "null"])
func anOddHeldSendLeavesTheEntryWhole(send: String) throws {
    let json = #"{"id":"e1","seq":1,"botId":"b1","rev":1,"kind":"user","turn":1,"createdAt":1,"updatedAt":1,"data":{"text":"once more","status":"failed","send":"# + send + "}}"
    let entry = try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
    #expect(entry.data.send == nil)
    #expect(entry.data.text == "once more" && entry.data.status == "failed")
}

@MainActor @Test func twoTapsOnOneGroupMakeOneCall() async throws {
    try await withStore { store, fake in
        let first = try await put(held(), in: store, fake)
        let second = try await put(held("e2", nonce: "n2"), in: store, fake)
        await fake.answer("retrySend", #"{"entry":\#(row("queued", rev: 6))}"#)
        await fake.hold("retrySend")
        store.retrySend(first)
        store.retrySend(first)
        store.retrySend(second)
        #expect(store.isRetryingSend(second))
        #expect(await until { await fake.waiting["retrySend"] == 1 })
        #expect(store.chat("b1").map(\.id) == ["e1", "e2"])
        await fake.release("retrySend")
        #expect(await until { !store.isRetryingSend(second) })
        #expect(await retries(fake) == 1)
        let waited = await fake.timeouts["retrySend"]
        #expect((waited ?? 0) > 30)
        #expect(store.chat("b1").first?.data.status == "queued")
        // A tap from a row drawn before the answer: nothing left to ask for.
        store.retrySend(first)
        try await Task.sleep(for: .milliseconds(100))
        #expect(await retries(fake) == 1)
        #expect(store.lastError == nil)
        await neverSent(fake)
    }
}

@MainActor @Test(arguments: ["queued", "sent"]) func anotherDeviceRetriedFirst(status: String) async throws {
    try await withStore { store, fake in
        let entry = try await put(held(), in: store, fake)
        await fake.answer("retrySend", #"{"entry":\#(row(status, rev: 6))}"#)
        store.retrySend(entry)
        #expect(await until { store.chat("b1").first?.data.status == status })
        #expect(await until { !store.isRetryingSend(entry) })
        #expect(store.chat("b1").map(\.id) == ["e1"])
        #expect(await retries(fake) == 1)
        #expect(store.lastError == nil)
        await neverSent(fake)
    }
}

@MainActor @Test func anAnswerOlderThanTheLiveEventDoesNotPutTheRowBack() async throws {
    try await withStore { store, fake in
        let entry = try await put(held(), in: store, fake)
        await fake.answer("retrySend", #"{"entry":\#(row("queued", rev: 6))}"#)
        await fake.hold("retrySend")
        store.retrySend(entry)
        #expect(await until { await fake.waiting["retrySend"] == 1 })
        await fake.emit(event(row("sent", rev: 7)))
        #expect(await until { store.chat("b1").first?.data.status == "sent" })
        await fake.release("retrySend")
        #expect(await until { !store.isRetryingSend(entry) })
        #expect(store.chat("b1").first?.data.status == "sent")
    }
}

@MainActor @Test func anErrorLeavesTheMessageHeld() async throws {
    try await withStore { store, fake in
        let entry = try await put(held(), in: store, fake)
        await fake.fail("retrySend", times: 1)
        store.retrySend(entry)
        #expect(await untilSettled { store.lastError != nil })
        #expect(await until { !store.isRetryingSend(entry) })
        #expect(store.chat("b1") == [entry])
        #expect(await retries(fake) == 1)
        await neverSent(fake)
    }
}

@MainActor @Test(arguments: [nil, "n1"] as [String?]) func aHeldMessageNeverGoesThroughSendOrIsRemoved(nonce: String?) async throws {
    try await withStore { store, fake in
        let entry = try await put(held(nonce: nonce), in: store, fake)
        store.retry(entry)
        store.discard(entry)
        try await Task.sleep(for: .milliseconds(200))
        #expect(store.chat("b1") == [entry])
        await neverSent(fake)
    }
}

@MainActor @Test func aMemberRetriesOnlyTheirOwnMessage() async throws {
    try await withStore(member: true) { store, fake in
        let other = try await put(held(nonce: nil), in: store, fake)
        let own = try await put(held("e2", nonce: "n2", group: "g2"), in: store, fake)
        #expect(!store.mayRetrySend(other))
        #expect(store.mayRetrySend(own))
        store.retrySend(other)
        try await Task.sleep(for: .milliseconds(100))
        #expect(await retries(fake) == 0)
    }
}

@MainActor @Test func theOwnerMayRetryAHeldMessageWithoutANonce() async throws {
    try await withStore { store, fake in
        let entry = try await put(held(nonce: nil), in: store, fake)
        #expect(store.mayRetrySend(entry))
    }
}

@MainActor @Test func aCachedHeldRowRetriedElsewhereIsCorrected() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let first = FakeRemote(.ready(.direct))
    let store = await online(first, storage: storage, computer: computer)
    let entry = try await put(held(), in: store, first)
    store.saveCache()
    store.retire()

    let fake = FakeRemote(.ready(.direct))
    let next = BotStore(computer: computer, storage: storage) { fake }
    defer { next.retire() }
    await next.cacheReady()
    #expect(next.chat("b1").first?.data.send == entry.data.send)
    next.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(event(row("sent", rev: 9)))
    #expect(await until { next.chat("b1").first?.data.status == "sent" })
    #expect(next.chat("b1").first?.data.send == nil)
}
