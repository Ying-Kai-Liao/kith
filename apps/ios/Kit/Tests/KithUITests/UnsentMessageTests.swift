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
    #expect(!FileManager.default.fileExists(atPath: URL.cachesDirectory.appending(path: "kith-attachments-\(storage.id)/\(attachment.id)").path()))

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

/// Where an unsent message's files are kept: per account, computer and message.
private func unsentFolder(_ storage: SharedStore.Context, _ computer: Computer? = nil, _ nonce: String? = nil) -> URL {
    var url = URL.applicationSupportDirectory.appending(path: "kith-unsent/\(storage.id)")
    if let computer { url.append(path: computer.id) }
    if let nonce { url.append(path: nonce) }
    return url
}

private func exists(_ url: URL) -> Bool { FileManager.default.fileExists(atPath: url.path(percentEncoded: false)) }

private func put(_ data: Data, at url: URL) throws {
    try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try data.write(to: url)
}

/// A failed message with files, as a relaunch finds it in the mirror.
private func failedEntry(_ nonce: String, files: [String]) -> Entry {
    var data = EntryData(text: "see these", status: "failed", clientNonce: nonce)
    data.attachments = files.map { Attachment(id: $0, name: "photo.jpg", size: 3) }
    return Entry(id: "local-\(nonce)", seq: Int64.max, botId: "b1", threadId: nil, rev: 0, kind: "user", turn: 0,
                 data: data, createdAt: 1, updatedAt: 0)
}

@MainActor private func onlineStore(_ computer: Computer, _ storage: SharedStore.Context, _ fake: FakeRemote) async -> BotStore {
    let store = BotStore(computer: computer, storage: storage) { fake }
    await store.cacheReady()
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1"))
    #expect(await until { store.connection == .online && store.bots["b1"] != nil })
    return store
}

@MainActor @Test func theFilesOfAnUnsentMessageAreThereAfterARelaunch() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let fake = FakeRemote(.ready(.direct))
    await fake.holdSends()
    let store = await onlineStore(computer, storage, fake)
    defer { Task { await fake.releaseSends() } }
    // As a share from another app arrives: mapped, and the source deleted right after.
    let source = URL.temporaryDirectory.appending(path: UUID().uuidString)
    let shared = Data(repeating: 7, count: 100_000)
    try shared.write(to: source)
    let mapped = try Data(contentsOf: source, options: .mappedIfSafe)
    store.send("look", to: "b1", files: [OutgoingFile(name: "clip.mov", data: mapped), OutgoingFile(name: "a.txt", data: Data([1, 2, 3]))])
    try FileManager.default.removeItem(at: source)
    let nonce = try #require(store.chat("b1").first?.data.clientNonce)
    let attachments = try #require(store.chat("b1").first?.data.attachments)
    let mirror = URL.cachesDirectory.appending(path: "kith-mirror-\(Bundle.main.bundleIdentifier ?? "app")-\(storage.id)-\(computer.id).json")
    #expect(await untilSettled { (try? String(contentsOf: mirror, encoding: .utf8))?.contains("local-\(nonce)") == true })
    // Killed now.
    store.retire()

    let second = FakeRemote(.ready(.direct))
    await second.holdSends()
    let next = await onlineStore(computer, storage, second)
    defer { next.retire(); Task { await second.releaseSends() } }
    #expect(await next.attachmentData(attachments[0], bot: "b1") == shared)
    #expect(await next.attachmentData(attachments[1], bot: "b1") == Data([1, 2, 3]))
    let failed = try #require(next.chat("b1").first)
    next.lastError = nil
    next.retry(failed)
    #expect(next.lastError == nil)
    #expect(await until { await second.uploadBodies.count == 2 })
    let bodies = await second.uploadBodies
    let uploads = try bodies.map { try JSONSerialization.jsonObject(with: $0) as? [String: Any] ?? [:] }
    #expect(uploads.map { $0["name"] as? String } == ["clip.mov", "a.txt"])
    #expect(uploads.map { ($0["data"] as? String).flatMap { Data(base64Encoded: $0) } } == [shared, Data([1, 2, 3])])
    // Still on the phone while it is on its way, and gone once the computer has it.
    #expect(exists(unsentFolder(storage, computer, nonce)))
    await second.releaseSends()
    #expect(await until { !exists(unsentFolder(storage, computer, nonce)) })
    #expect(await second.sentBodies.count == 1)
}

@MainActor @Test func theFilesGoWhenTheirMessageDoes() async throws {
    let (storage, suite) = context()
    let (other, otherSuite) = context()
    defer {
        storage.erase(); other.erase()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
        UserDefaults(suiteName: otherSuite)?.removePersistentDomain(forName: otherSuite)
    }
    let computer = randomComputer("Mac")
    let theirs = unsentFolder(other, computer, "n1").appending(path: UUID().uuidString)
    try put(Data([1]), at: theirs)
    // No message names these: a leftover, and a write the app was killed in.
    let orphan = unsentFolder(storage, computer, "gone")
    let half = unsentFolder(storage, computer, ".n9.tmp")
    try put(Data([1]), at: orphan.appending(path: UUID().uuidString))
    try put(Data([1]), at: half.appending(path: UUID().uuidString))

    let fake = FakeRemote(.ready(.direct))
    await fake.holdSends()
    let store = await onlineStore(computer, storage, fake)
    defer { store.retire(); Task { await fake.releaseSends() } }
    #expect(await until { !exists(orphan) && !exists(half) })

    store.send("one", to: "b1", files: [OutgoingFile(name: "a.txt", data: Data([1]))])
    store.send("two", to: "b1", files: [OutgoingFile(name: "b.txt", data: Data([2]))])
    let locals = store.chat("b1")
    let first = try #require(locals.first?.data.clientNonce)
    let second = try #require(locals.last?.data.clientNonce)
    #expect(await until { exists(unsentFolder(storage, computer, first)) && exists(unsentFolder(storage, computer, second)) })

    store.discard(locals[0])
    #expect(await until { !exists(unsentFolder(storage, computer, first)) })
    #expect(exists(unsentFolder(storage, computer, second)))

    // The computer's own copy arrives, as on a catch-up after the app died: the files go with the local entry.
    store.saveCache()
    store.retire()
    let next = BotStore(computer: computer, storage: storage) { FakeRemote(.connecting) }
    defer { next.retire() }
    await next.cacheReady()
    #expect(exists(unsentFolder(storage, computer, second)))
    var data = EntryData(text: "two")
    data.clientNonce = second
    next.upsert(Entry(id: "e1", seq: 1, botId: "b1", threadId: nil, rev: 2, kind: "user", turn: 1, data: data, createdAt: 1, updatedAt: 1))
    next.saveCache()
    #expect(await until { !exists(unsentFolder(storage, computer, second)) })
    #expect(exists(theirs))
}

@MainActor @Test func aHalfKeptSetOfFilesCountsAsMissing() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let fake = FakeRemote(.ready(.direct))
    let store = await onlineStore(computer, storage, fake)
    defer { store.retire() }
    let kept = UUID().uuidString
    let local = failedEntry("n1", files: [kept, UUID().uuidString])
    store.upsert(local)
    try put(Data([1]), at: unsentFolder(storage, computer, "n1").appending(path: kept))
    store.lastError = nil
    store.retry(local)
    #expect(store.lastError?.contains("Attach") == true)
    try await Task.sleep(for: .milliseconds(200))
    #expect(await fake.sent.isEmpty)
}

@MainActor @Test func erasingAnAccountRemovesItsFilesAndNoOthers() async throws {
    let (storage, suite) = context()
    let (other, otherSuite) = context()
    defer {
        storage.erase(); other.erase()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
        UserDefaults(suiteName: otherSuite)?.removePersistentDomain(forName: otherSuite)
    }
    let computer = randomComputer("Mac")
    let fake = FakeRemote(.ready(.direct))
    let store = await onlineStore(computer, storage, fake)
    let cache = URL.cachesDirectory.appending(path: "kith-attachments-\(storage.id)")
    let theirCache = URL.cachesDirectory.appending(path: "kith-attachments-\(other.id)").appending(path: UUID().uuidString)
    try put(Data([1]), at: theirCache)

    // A delivered file is cached for this account; an unsent one is kept for it.
    store.send("sent", to: "b1", files: [OutgoingFile(name: "a.txt", data: Data([1]))])
    #expect(await until { await fake.sent.count == 1 })
    #expect(await until { (try? FileManager.default.contentsOfDirectory(atPath: cache.path(percentEncoded: false)))?.count == 1 })
    await fake.holdSends()
    store.send("unsent", to: "b1", files: [OutgoingFile(name: "b.txt", data: Data([2]))])
    #expect(await until { exists(unsentFolder(storage)) })

    // Signing out: the store is retired first.
    store.retire()
    storage.erase()
    #expect(!exists(unsentFolder(storage)))
    #expect(!exists(cache))
    #expect(exists(theirCache))
    await fake.releaseSends()
    try await Task.sleep(for: .milliseconds(200))
    #expect(!exists(unsentFolder(storage)))
    #expect(!exists(cache))
}

@MainActor @Test func theOldSharedAttachmentFolderIsDeleted() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let old = URL.cachesDirectory.appending(path: "kith-attachments")
    try put(Data([1]), at: old.appending(path: UUID().uuidString))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { FakeRemote(.connecting) }
    defer { store.retire() }
    await store.cacheReady()
    #expect(await until { !exists(old) })
}

@MainActor @Test func removingAComputerRemovesWhatWasKeptOfItAndNothingElse() async throws {
    let (storage, suite) = context()
    let (other, otherSuite) = context()
    defer {
        storage.erase(); other.erase()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
        UserDefaults(suiteName: otherSuite)?.removePersistentDomain(forName: otherSuite)
    }
    let computer = randomComputer("Mac")
    let second = randomComputer("Studio")
    func mirror(_ storage: SharedStore.Context, _ computer: Computer) -> URL {
        URL.cachesDirectory.appending(path: "kith-mirror-\(Bundle.main.bundleIdentifier ?? "app")-\(storage.id)-\(computer.id).json")
    }
    // Another computer's, and another account's on the same computer. Neither has a store here to sweep them.
    let others = [(storage, second), (other, computer)].flatMap { context, computer in
        [unsentFolder(context, computer, "n1").appending(path: UUID().uuidString), mirror(context, computer)]
    }
    for url in others { try put(Data([1]), at: url) }

    storage.computers = [computer]
    let fake = FakeRemote(.ready(.direct))
    await fake.holdSends()
    let accounts = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { fake }
    }
    defer { accounts.retire(); Task { await fake.releaseSends() } }
    let store = try #require(accounts.store(for: computer.id))
    await store.cacheReady()
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("b1"))
    #expect(await until { store.connection == .online && store.bots["b1"] != nil })
    store.send("unsent", to: "b1", files: [OutgoingFile(name: "a.txt", data: Data([1]))])
    #expect(await until { exists(unsentFolder(storage, computer)) && exists(mirror(storage, computer)) })

    // With a save asked for and not yet made, as leaving the app does it.
    store.saveSoon()
    accounts.forget(computer.id)
    // At once: the computer may be added again straight away, and must not read the old file.
    #expect(!exists(unsentFolder(storage, computer)))
    #expect(!exists(mirror(storage, computer)))
    // Neither the send still on its way nor a save puts anything back.
    await fake.releaseSends()
    store.saveCache()
    try await Task.sleep(for: .milliseconds(2500))
    #expect(!exists(unsentFolder(storage, computer)))
    #expect(!exists(mirror(storage, computer)))
    accounts.forget(computer.id)
    for url in others { #expect(exists(url)) }
}
