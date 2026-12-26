import Foundation
import Testing
@testable import KithKit
@testable import KithUI

/// An open chat ends when its agent is taken away from an invited person, and comes back when it is given back.

private func hello(granted: [String]?) throws -> Hello {
    let list = granted.map { agents in
        #","grantedAgents":[\#(agents.map { #"{"agent":"\#($0)","role":"guest"}"# }.joined(separator: ","))]"#
    } ?? ""
    let json = #"{"hostId":"h1","name":"Mac","version":"0.1.0","protocol":1,"minProtocol":1,"os":"macos","rev":4\#(list)}"#
    return try JSONDecoder().decode(Hello.self, from: Data(json.utf8))
}

private func bot(_ id: String, kind: String = "agent", hqAgent: String? = nil) throws -> Bot {
    let agent = hqAgent.map { #","hqAgent":"\#($0)""# } ?? ""
    let json = #"{"id":"\#(id)","name":"Coder","kind":"\#(kind)","rev":1\#(agent)}"#
    return try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
}

@MainActor private func withStore(_ body: (BotStore) throws -> Void) rethrows {
    let suite = "LostAccessTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = Computer(id: UUID().uuidString, name: "Mac", signKey: "test")
    let store = BotStore(computer: computer, storage: storage) { FakeRemote(.connecting) }
    defer { store.retire() }
    try body(store)
}

@MainActor @Test func aTakenAwayAgentClosesItsChatUntilItIsGivenBack() throws {
    try withStore { store in
        store.bots["coder"] = try bot("coder", hqAgent: "coder")
        store.hello = try hello(granted: ["coder", "house"])
        #expect(!store.lostAccess("coder"))
        #expect(store.closedLine("coder") == nil)

        // Several resyncs in a row, taken away.
        for _ in 0..<2 {
            store.hello = try hello(granted: ["house"])
            #expect(store.lostAccess("coder"))
            #expect(store.closedLine("coder") == "Coder is no longer shared with you.")
        }
        // The bot stays: it names the cover, and the host may not send it again.
        #expect(store.bots["coder"] != nil)

        store.hello = try hello(granted: ["coder"])
        #expect(!store.lostAccess("coder"))
        #expect(store.closedLine("coder") == nil)

        store.hello = try hello(granted: [])
        #expect(store.lostAccess("coder"))
    }
}

@MainActor @Test func nothingClosesForAnOwnerARoomOrWithoutHello() throws {
    try withStore { store in
        store.bots["coder"] = try bot("coder", hqAgent: "coder")
        store.bots["room"] = try bot("room", kind: "group")
        store.bots["scratch"] = try bot("scratch")
        store.bots["blank"] = try bot("blank", hqAgent: "")
        // Before the first hello.
        #expect(!store.lostAccess("coder"))
        // The owner's hello has no list.
        store.hello = try hello(granted: nil)
        #expect(!store.lostAccess("coder"))

        store.hello = try hello(granted: [])
        #expect(!store.lostAccess("room"))
        #expect(!store.lostAccess("scratch"))
        #expect(!store.lostAccess("blank"))
        #expect(!store.lostAccess("unknown"))
    }
}

@MainActor @Test func aClosedRoomKeepsItsLine() throws {
    withStore { store in
        store.closedRooms["room"] = "Trip"
        #expect(store.closedLine("room") == MemberRoomLogic.closedLine(room: "Trip"))
    }
}

/// Back on the cover clears the app's open chat, and only when it is this chat on this computer.
@MainActor @Test func backLeavesOnlyTheChatItCovers() {
    let suite = "LostAccessTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    storage.erase()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let accounts = AccountStore(storage: storage, cloud: nil) { computer in
        BotStore(computer: computer, storage: storage) { FakeRemote(.connecting) }
    }
    accounts.setActive(false)
    defer { accounts.retire() }
    let open = BotReference(accountId: nil, computerId: "mac", botId: "coder")

    accounts.selection = open
    accounts.closeChat("house", on: "mac")
    accounts.closeChat("coder", on: "other")
    #expect(accounts.selection == open)
    accounts.closeChat("coder", on: "mac")
    #expect(accounts.selection == nil)
}
