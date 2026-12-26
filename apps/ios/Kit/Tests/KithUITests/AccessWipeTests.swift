import Foundation
import Testing
@testable import KithKit
@testable import KithUI

/// A taken-away agent's messages leave an invited person's phone, and come back when it is given back.

private func helloJSON(granted: [String]?) -> String {
    let list = granted.map { agents in
        #","grantedAgents":[\#(agents.map { #"{"agent":"\#($0)","role":"guest"}"# }.joined(separator: ","))]"#
    } ?? ""
    return #"{"hostId":"h1","name":"Mac","version":"0.1.0","protocol":1,"minProtocol":1,"os":"macos","backends":[],"rev":0\#(list)}"#
}

private func botJSON(_ id: String, kind: String = "agent", hqAgent: String? = nil) -> String {
    let agent = hqAgent.map { #","hqAgent":"\#($0)""# } ?? ""
    return #"{"type":"bot","bot":{"id":"\#(id)","name":"Bot","kind":"\#(kind)","rev":1,"lastAt":1,"lastMessage":"last words","lastSummary":"a summary"\#(agent)}}"#
}

private func entryJSON(_ id: String, chat: String, rev: Int, thread: String? = nil) -> String {
    let thread = thread.map { #","threadId":"\#($0)""# } ?? ""
    return #"{"type":"entry","entry":{"id":"\#(id)","seq":\#(rev),"botId":"\#(chat)","rev":\#(rev),"kind":"agent","turn":1,"createdAt":1,"updatedAt":1,"data":{"text":"words of \#(id)"}\#(thread)}}"#
}

private struct Phone {
    let storage: SharedStore.Context
    let suite: String
    let computer = randomComputer("Mac")

    init() { (storage, suite) = context() }

    var mirror: URL {
        URL.cachesDirectory.appending(path: "kith-mirror-\(Bundle.main.bundleIdentifier ?? "app")-\(storage.id)-\(computer.id).json")
    }

    var file: String { (try? String(contentsOf: mirror, encoding: .utf8)) ?? "" }

    func erase() {
        storage.erase()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
    }

    /// A launch: the cache read, a hello granting `granted`, and the events stream open.
    @MainActor func launch(granted: [String]?) async -> (BotStore, FakeRemote) {
        let fake = FakeRemote(.ready(.direct))
        await fake.setHello(helloJSON(granted: granted))
        let store = BotStore(computer: computer, storage: storage) { fake }
        await store.cacheReady()
        store.setActive(true)
        #expect(await until { await fake.eventSince.count == 1 })
        return (store, fake)
    }
}

/// The link drops and comes back: a new hello, then a new events stream.
@MainActor private func reconnect(_ fake: FakeRemote, granted: [String]?) async {
    let before = await fake.eventSince.count
    await fake.setHello(helloJSON(granted: granted))
    await fake.set(.connecting)
    await fake.set(.ready(.direct))
    #expect(await until { await fake.eventSince.count == before + 1 })
}

/// Chats with a granted agent (`coder`, with a thread), another agent, a group and a bot without an agent.
@MainActor private func fill(_ store: BotStore, _ fake: FakeRemote) async {
    await fake.emit(botJSON("coder", hqAgent: "coder"))
    await fake.emit(botJSON("house", hqAgent: "house"))
    await fake.emit(botJSON("room", kind: "group"))
    await fake.emit(botJSON("scratch"))
    await fake.emit(entryJSON("c1", chat: "coder", rev: 2))
    await fake.emit(entryJSON("c2", chat: "coder", rev: 3, thread: "c1"))
    await fake.emit(entryJSON("h1", chat: "house", rev: 4))
    await fake.emit(entryJSON("r1", chat: "room", rev: 5))
    await fake.emit(entryJSON("s1", chat: "scratch", rev: 6))
    #expect(await until { store.connection == .online && store.entries["scratch"] != nil })
}

private let everyAgent = ["coder", "house"]

@MainActor private func expectWiped(_ store: BotStore, _ phone: Phone) async {
    #expect(store.allEntries("coder").allSatisfy { $0.id.hasPrefix("local-") })
    #expect(store.bots["coder"]?.name == "Bot")
    #expect(store.bots["coder"]?.lastMessage == nil)
    #expect(store.bots["coder"]?.lastSummary == nil)
    #expect(store.lostAccess("coder"))
    // The other chats keep theirs.
    for (chat, entry) in [("house", "h1"), ("room", "r1"), ("scratch", "s1")] {
        #expect(store.allEntries(chat).map(\.id) == [entry])
        #expect(store.bots[chat]?.lastMessage == "last words")
    }
    #expect(await untilSettled { !phone.file.isEmpty && !phone.file.contains("words of c") })
    #expect(phone.file.contains("words of h1"))
}

@MainActor @Test func aLostChatLeavesThePhoneAndComesBackWhenGrantedAgain() async throws {
    let phone = Phone()
    defer { phone.erase() }
    let (store, fake) = await phone.launch(granted: everyAgent)
    defer { store.retire(); Task { await fake.releaseSends() } }
    await fill(store, fake)
    await fake.holdSends()
    store.send("not sent yet", to: "coder", files: [OutgoingFile(name: "a.txt", data: Data([1, 2, 3]))])
    store.setComposerDraft("half a thought", for: "coder")
    let local = try #require(store.chat("coder").last)
    store.historyComplete = ["coder", "house"]
    store.saveCache()

    await reconnect(fake, granted: ["house"])
    await expectWiped(store, phone)
    #expect(store.historyComplete == ["house"])
    // What the computer doesn't have stays, hidden.
    #expect(store.chat("coder").map(\.id) == [local.id])
    #expect(store.unsentFiles(of: local).map(\.data) == [Data([1, 2, 3])])
    #expect(store.composerDraft(for: "coder") == "half a thought")
    #expect(phone.file.contains(local.id))

    // The same hello again changes and writes nothing.
    try FileManager.default.removeItem(at: phone.mirror)
    await reconnect(fake, granted: ["house"])
    try await Task.sleep(for: .milliseconds(200))
    #expect(!FileManager.default.fileExists(atPath: phone.mirror.path(percentEncoded: false)))

    // Given back: everything is asked for again, once.
    await reconnect(fake, granted: everyAgent)
    #expect(await fake.eventSince.last == 0)
    #expect(store.chat("coder").map(\.id) == [local.id])
    #expect(store.unsentFiles(of: local).map(\.data) == [Data([1, 2, 3])])
    #expect(store.composerDraft(for: "coder") == "half a thought")
    await fill(store, fake)
    #expect(store.chat("coder").map(\.id) == ["c1", local.id])
    await reconnect(fake, granted: everyAgent)
    #expect(await fake.eventSince.last == 6)
}

@MainActor @Test func aChatLostBeforeALaunchIsWipedAndRefetchedAfterAnother() async throws {
    let phone = Phone()
    defer { phone.erase() }
    let (first, fake) = await phone.launch(granted: everyAgent)
    await fill(first, fake)
    first.saveCache()
    first.retire()

    // Nothing goes before a hello. Retiring saves a cache with no host version, which would refetch everything at
    // the next launch, so the file is put back.
    let saved = try Data(contentsOf: phone.mirror)
    let offline = BotStore(computer: phone.computer, storage: phone.storage) { FakeRemote(.connecting) }
    await offline.cacheReady()
    #expect(offline.allEntries("coder").map(\.id) == ["c1", "c2"])
    offline.retire()
    try saved.write(to: phone.mirror)

    let (lost, _) = await phone.launch(granted: ["house"])
    await expectWiped(lost, phone)
    lost.retire()

    let (back, second) = await phone.launch(granted: everyAgent)
    defer { back.retire() }
    #expect(await second.eventSince == [0])
    await fill(back, second)
    back.saveCache()
    back.retire()
    // Once: the next launch asks only for what is new.
    let (later, third) = await phone.launch(granted: everyAgent)
    defer { later.retire() }
    #expect(await third.eventSince == [6])
}

@MainActor @Test func theOwnerKeepsEveryChat() async throws {
    let phone = Phone()
    defer { phone.erase() }
    let (store, fake) = await phone.launch(granted: nil)
    defer { store.retire() }
    await fill(store, fake)
    await reconnect(fake, granted: nil)
    #expect(await fake.eventSince.last == 6)
    #expect(store.allEntries("coder").map(\.id) == ["c1", "c2"])
    #expect(store.bots["coder"]?.lastMessage == "last words")
}
