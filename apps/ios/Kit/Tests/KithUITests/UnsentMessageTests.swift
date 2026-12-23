import Foundation
import Testing
@testable import KithKit
@testable import KithUI

// Messages the computer doesn't have yet: a kill while sending, a resend whose files are gone, a photo on its way.

private func botEvent(_ id: String) -> String {
    #"{"type":"bot","bot":{"id":"\#(id)","name":"Bot","rev":1,"lastAt":1}}"#
}

@MainActor @Test func aSendingMessageSurvivesTheAppBeingKilled() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let fake = FakeRemote(.ready(.direct))
    await fake.holdSends()
    let store = BotStore(computer: computer, storage: storage) { fake }
    defer { store.retire(); Task { await fake.releaseSends() } }
    await store.cacheReady()
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1"))
    #expect(await until { store.connection == .online && store.bots["b1"] != nil })
    // The delayed save the events scheduled would write the message too: without it, only `send` writes.
    store.saveTask?.cancel()
    store.send("on its way", to: "b1")
    let nonce = try #require(store.chat("b1").first?.data.clientNonce)

    let file = URL.cachesDirectory.appending(path: "kith-mirror-\(Bundle.main.bundleIdentifier ?? "app")-\(storage.id)-\(computer.id).json")
    #expect(await untilSettled { (try? String(contentsOf: file, encoding: .utf8))?.contains("local-\(nonce)") == true })
    // Killed now: the next launch reads what `send` wrote.
    let next = BotStore(computer: computer, storage: storage) { FakeRemote(.connecting) }
    defer { next.retire() }
    await next.cacheReady()
    let kept = next.chat("b1")
    #expect(kept.map(\.id) == ["local-\(nonce)"])
    #expect(kept.first?.data.status == "failed")
    #expect(kept.first?.data.text == "on its way")

    // The host did get it: its copy takes the place of the local one.
    var data = EntryData(text: "on its way")
    data.clientNonce = nonce
    next.upsert(Entry(id: "e1", seq: 1, botId: "b1", threadId: nil, rev: 2, kind: "user", turn: 1, data: data, createdAt: 1, updatedAt: 1))
    #expect(next.chat("b1").map(\.id) == ["e1"])
}

@MainActor @Test func resendWithoutTheFilesSendsNothingAndAsksForThemAgain() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let fake = FakeRemote(.ready(.direct))
    let store = BotStore(computer: computer, storage: storage) { fake }
    defer { store.retire() }
    await store.cacheReady()
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1"))
    #expect(await until { store.connection == .online })
    // As a relaunch leaves it: the message and its attachment names, not the bytes. With words, and files alone.
    for (nonce, text) in [("n1", "see these"), ("n2", "")] {
        var data = EntryData(text: text, status: "failed", clientNonce: nonce)
        data.attachments = [Attachment(id: UUID().uuidString, name: "photo.jpg", size: 3)]
        let local = Entry(id: "local-\(nonce)", seq: Int64.max, botId: "b1", threadId: nil, rev: 0, kind: "user", turn: 0,
                          data: data, createdAt: 1, updatedAt: 0)
        store.upsert(local)
        store.lastError = nil
        store.retry(local)
        #expect(store.lastError?.contains("Attach") == true)
        #expect(store.chat("b1").first { $0.id == local.id }?.data.status == "failed")
    }
    try await Task.sleep(for: .milliseconds(200))
    #expect(await fake.sent.isEmpty)
}

@MainActor @Test func aPhotoShowsWhileSendingAndItsUploadIsNeverAskedFor() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    await fake.holdSends()
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { fake }
    defer { store.retire(); Task { await fake.releaseSends() } }
    await store.cacheReady()
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1"))
    #expect(await until { store.connection == .online })
    let bytes = Data([1, 2, 3])
    store.send("look", to: "b1", files: [OutgoingFile(name: "photo.jpg", data: bytes)])
    let attachment = try #require(store.chat("b1").first?.data.attachments?.first)
    #expect(await store.attachmentData(attachment, bot: "b1") == bytes)

    // From memory: no second copy on disk.
    #expect(!FileManager.default.fileExists(atPath: URL.cachesDirectory.appending(path: "kith-attachments/\(attachment.id)").path()))

    // Without the bytes (a relaunch) the computer still has no upload by this id to give back.
    store.outgoingFiles = [:]
    #expect(await store.attachmentData(attachment, bot: "b1") == nil)
    #expect(await !fake.calls.contains("readUpload"))
}

@MainActor @Test func resendAfterARelaunchKeepsTheSameIdAndOptions() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let fake = FakeRemote(.ready(.direct))
    await fake.holdSends()
    let store = BotStore(computer: computer, storage: storage) { fake }
    defer { store.retire(); Task { await fake.releaseSends() } }
    await store.cacheReady()
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(#"{"type":"bot","bot":{"id":"g1","name":"Team","kind":"group","rev":1,"lastAt":1}}"#)
    #expect(await until { store.connection == .online && store.bots["g1"] != nil })
    store.setComposerDraft("Start over", for: "g1", thread: "new-chat")
    #expect(store.sendComposerDraft(to: "g1", newTask: true, budget: 25, delivery: .queue, fresh: true))
    let nonce = try #require(store.chat("g1").first?.data.clientNonce)
    store.saveCache()

    let second = FakeRemote(.ready(.direct))
    let next = BotStore(computer: computer, storage: storage) { second }
    defer { next.retire() }
    await next.cacheReady()
    next.setActive(true)
    #expect(await until { await second.subscribed })
    await second.emit(botEvent("b1"))
    #expect(await until { next.connection == .online })
    let failed = try #require(next.chat("g1").first)
    next.retry(failed)
    #expect(await until { await second.sentBodies.count == 1 })
    let sent = await second.sentBodies
    let json = try JSONSerialization.jsonObject(with: sent[0])
    let body = try #require(json as? [String: Any])
    #expect(body["botId"] as? String == "g1")
    #expect(body["clientNonce"] as? String == nonce)
    #expect(body["newTask"] as? Bool == true)
    #expect(body["budget"] as? Int == 25)
    #expect(body["queueOnly"] as? Bool == true)
}
