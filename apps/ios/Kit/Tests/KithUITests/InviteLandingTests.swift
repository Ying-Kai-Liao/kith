import Foundation
import Testing
@testable import KithKit
@testable import KithUI

// One invite screen: signing in is the accept, and the person lands in the chat they were invited to.

private func bot(_ json: String) throws -> Bot { try JSONDecoder().decode(Bot.self, from: Data(json.utf8)) }

@Test func signingInStartsTheJoinOnceAndNothingElseDoes() {
    #expect(InviteJoin.shouldStart(signedIn: true, started: false, wished: true, used: false))
    #expect(!InviteJoin.shouldStart(signedIn: false, started: false, wished: true, used: false))
    #expect(!InviteJoin.shouldStart(signedIn: true, started: true, wished: true, used: false))
    // A used invite may not be theirs: always the Join button.
    #expect(!InviteJoin.shouldStart(signedIn: true, started: false, wished: true, used: true))
}

@Test func theInviteSaysWhereTheChatsLive() {
    #expect(InviteJoin.trustLine(owner: "Kai") == "Your chats with these agents are kept on Kai's Mac. Only join if you know Kai.")
}

@Test func theInviteeLandsInTheRoomTheyWereSeatedIn() throws {
    let room = HostContract.MyRoom(id: "room-1", name: "5 Dec demo", agents: [], stay: 1)
    let items = [InvitePreviewItem(kind: .agent, id: "designer", name: "Designer", suitableFor: "x"),
                 InvitePreviewItem(kind: .room, id: "room-1", name: "5 Dec demo", suitableFor: "x")]
    let bots = [try bot(#"{"id":"designer","name":"Designer"}"#)]
    #expect(InviteLanding.botId(items: items, rooms: [room], bots: bots, granted: []) == "room-1")
    // A seated room wins even when the preview didn't name it.
    #expect(InviteLanding.botId(items: [], rooms: [room], bots: bots, granted: []) == "room-1")
}

@Test func withoutARoomTheInviteeLandsInTheFirstSharedAgent() throws {
    let bots = [try bot(#"{"id":"b2","name":"Zed","hqAgent":"zed"}"#), try bot(#"{"id":"b1","name":"Ada","hqAgent":"ada"}"#)]
    let items = [InvitePreviewItem(kind: .agent, id: "zed", name: "Zed", suitableFor: "x")]
    #expect(InviteLanding.botId(items: items, rooms: [], bots: bots, granted: []) == "b2")
    #expect(InviteLanding.botId(items: [], rooms: [], bots: bots, granted: [GrantedAgent(agent: "zed")]) == "b2")
    #expect(InviteLanding.botId(items: [], rooms: [], bots: bots, granted: []) == "b1")
    #expect(InviteLanding.botId(items: [], rooms: [], bots: [], granted: []) == nil)
}
