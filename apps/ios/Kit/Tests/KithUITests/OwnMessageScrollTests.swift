import Foundation
import SwiftUI
import Testing
@testable import KithKit
@testable import KithUI

// Who brings a reader who scrolled up back to the newest message: their own new message, nobody else's.

@MainActor private func withStore(invitee: Bool = false, _ body: (BotStore) -> Void) {
    let suite = "OwnMessageScrollTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "test"),
                         storage: SharedStore.Context(accountID: UUID().uuidString, suite: suite)) { FakeRemote(.connecting) }
    defer { store.retire() }
    if invitee { store.myRooms["room"] = HostContract.MyRoom(id: "room", name: "Spring menu", agents: [], stay: 1) }
    body(store)
}

private func entry(_ id: String = "e1", sender: String? = nil, nonce: String? = nil, prompter: String? = nil, kind: String = "user") -> Entry {
    var data = EntryData(text: "hi", clientNonce: nonce)
    data.sender = sender.map { try! JSONDecoder().decode(EntrySender.self, from: Data($0.utf8)) }
    data.prompter = prompter.map { EntryPrompter(kind: $0, name: "daily") }
    return Entry(id: id, seq: 1, botId: "room", rev: 1, kind: kind, turn: 1, data: data, createdAt: 1000, updatedAt: 1000)
}

private let robin = #"{"person":"guest-1a2b3c","name":"Robin Park"}"#

/// The newest row is `e`, new since the list last drew, as `ThreadView` builds it.
@MainActor private func brings(_ e: Entry, _ store: BotStore, under: [String] = [], had: Set<String> = ["old"]) -> Bool {
    var rows = [ConversationRow("old") { Color.clear }, ConversationRow(e.id, isOwnMessage: store.isOwnMessage(e)) { Color.clear }]
    rows += under.map { ConversationRow($0, trails: true) { Color.clear } }
    return ConversationRow.bringsDown(rows, had: had)
}

@MainActor @Test func ownersViewOnlyTheOwnersOwnMessageBringsThemDown() {
    withStore { store in
        // Sending (no prompter yet), the host's copy, from a terminal, and an older host's line.
        #expect(brings(entry(nonce: "n1"), store))
        #expect(brings(entry(nonce: "n1", prompter: "app"), store))
        #expect(brings(entry(prompter: "terminal"), store))
        #expect(brings(entry(), store))
        #expect(!brings(entry(sender: robin), store))
        #expect(!brings(entry(sender: #"{"botId":"bg1","name":"Grok"}"#), store))
        for other in ["manager", "schedule", "agent", "person"] { #expect(!brings(entry(prompter: other), store)) }
        #expect(!brings(entry(kind: "agent"), store))
    }
}

@MainActor @Test func anInvitedPersonsViewOnlyTheirOwnMessageBringsThemDown() {
    withStore(invitee: true) { store in
        // The host gives the nonce to its sender alone, so their own from another device is theirs too.
        #expect(brings(entry(nonce: "n1"), store))
        #expect(brings(entry(sender: robin, nonce: "n1"), store))
        #expect(!brings(entry(), store))
        #expect(!brings(entry(sender: robin), store))
    }
}

@MainActor @Test func theLinesUnderTheNewestMessageNeitherHideASendNorRepeatIt() {
    withStore(invitee: true) { store in
        // "Asked Video", the catch-up line or the working line sit under one's own message as it goes out.
        #expect(brings(entry("user-n1", nonce: "n1"), store, under: ["asked", "working"]))
        // Such a line going away leaves an old message newest: the reader who scrolled up stays.
        #expect(!brings(entry("user-n1", nonce: "n1"), store, had: ["old", "user-n1", "working"]))
    }
}

@MainActor @Test func thePhotoLineComingOrGoingMovesNobody() {
    withStore(invitee: true) { store in
        // The photo line trails too, as `ThreadView` builds it.
        #expect(brings(entry("user-n1", nonce: "n1"), store, under: ["photo-notice"]))
        #expect(!brings(entry("user-n1", nonce: "n1"), store, under: ["photo-notice"], had: ["old", "user-n1"]))
        #expect(!brings(entry("user-n1", nonce: "n1"), store, had: ["old", "user-n1", "photo-notice"]))
        #expect(!brings(entry(sender: robin), store, under: ["photo-notice"]))
    }
}
