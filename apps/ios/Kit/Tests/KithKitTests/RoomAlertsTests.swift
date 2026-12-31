import Foundation
import Testing
@testable import KithKit

@Test func whoIsInLeavesOutZeroes() {
    #expect(WhoIsIn.line(people: 3, agents: 1) == "3 people, 1 agent")
    #expect(WhoIsIn.line(people: 3, agents: 0) == "3 people")
    #expect(WhoIsIn.line(people: 0, agents: 2) == "2 agents")
    #expect(WhoIsIn.line(people: 1, agents: 0) == "Only you")
    #expect(WhoIsIn.line(people: 0, agents: 0) == "Only you")
    #expect(WhoIsIn.line(people: 2, agents: 1, bots: 1) == "2 people, 1 agent, 1 bot")
}

@Test func aRowCountsPeopleAndQuestionsAsOneNumber() {
    let both = RowAttention(waiting: 1, unread: 4, unreadPeople: 2, muted: false)
    #expect(both.count == 3 && both.messages == 2 && !both.unread)
    let agentOnly = RowAttention(waiting: 0, unread: 1, unreadPeople: 0, muted: false)
    #expect(agentOnly.count == 0 && agentOnly.unread)
    // Join and leave lines and your own words are counted by nobody.
    let quiet = RowAttention(waiting: 0, unread: 0, unreadPeople: 0, muted: false)
    #expect(quiet.count == 0 && !quiet.unread)
}

@Test func anOlderComputerShowsWhatItDid() {
    let old = RowAttention(waiting: 2, unread: 5, unreadPeople: nil, muted: false)
    #expect(old.count == 2 && old.messages == 0 && old.unread)
}

@Test func theRowNamesPeopleByTheirFirstName() {
    #expect(RowPreview.firstNamed("Ines Duarte: hi", people: ["Ines Duarte"]) == "Ines: hi")
    #expect(RowPreview.firstNamed("A guest: hi", people: ["A guest"]) == "A guest: hi")
    #expect(RowPreview.firstNamed("designer: done", people: ["Ines Duarte"]) == "designer: done")
}

private func entry(_ seq: Int64, _ kind: String, _ data: [String: Any]) throws -> Entry {
    let json: [String: Any] = ["id": "e\(seq)", "seq": seq, "botId": "r", "rev": seq, "kind": kind, "turn": 1,
                               "data": data, "createdAt": seq, "updatedAt": seq]
    return try JSONDecoder().decode(Entry.self, from: JSONSerialization.data(withJSONObject: json))
}

@Test func anInvitedPersonsRowSaysWhoSpokeLast() throws {
    let room = HostContract.MyRoom(id: "r", name: "Spring menu", agents: ["designer"],
                                   agentList: [HostContract.MyRoomAgent(id: "d", name: "designer")], ownerName: "Rowan Pike", stay: 1,
                                   members: [HostContract.MyRoomMember(name: "Ines Duarte", owner: false, you: false, key: "p_1")],
                                   unreadPeople: 0)
    let joined = try entry(9, "notice", ["text": "Callum joined", "notice": "personJoined"])
    func line(_ e: Entry) -> String? { RowPreview.member([e, joined], room: room)?.line }
    #expect(line(try entry(1, "user", ["text": "Can you send it?", "sender": ["person": "p_1", "name": "Ines Duarte"]])) == "Ines: Can you send it?")
    #expect(line(try entry(2, "user", ["text": "Friday."])) == "Rowan: Friday.")
    #expect(line(try entry(3, "user", ["text": "Mine", "clientNonce": "n"])) == "You: Mine")
    #expect(line(try entry(4, "agent", ["text": "Done.", "final": true, "author": "d"])) == "designer: Done.")
    #expect(line(try entry(5, "user", ["text": "", "status": "unsent", "sender": ["person": "p_1", "name": "Ines Duarte"]])) == "Ines: Message unsent")
    #expect(RowPreview.member([joined], room: room) == nil)
}

/// The app ships before the computer's side does: with today's host, rows, the switch and taps are as they were.
@Test func anOlderHostWithoutUnreadPeopleOrMutedShowsWhatTodayShows() throws {
    let room = try JSONDecoder().decode(HostContract.MyRoom.self, from: Data(#"{"id":"r","name":"Spring menu","agents":["designer"],"stay":1,"unread":3}"#.utf8))
    #expect(room.unreadPeople == nil)
    // No `muted`: no switch, and nothing to call `muteRoom` with.
    #expect(room.muted == nil)

    let bot = try #require(MemberRoomLogic.bot(for: room))
    #expect(bot.unreadPeople == nil)
    let mark = RowAttention(waiting: 0, unread: bot.unread, unreadPeople: bot.unreadPeople, muted: false)
    #expect(mark.count == 0 && mark.unread && mark.messages == 0 && !mark.muted)
    let said = try entry(1, "user", ["text": "Friday."])
    #expect(RowPreview.member([said], room: room)?.line == "Friday.")

    let push = try #require(PushTap(category: "done", info: ["ctx": "c", "computerId": "mac", "botId": "r"]))
    #expect(push.botId == "r" && push.computerId == "mac" && !push.isMessage && push.entryId == nil)
}

@Test func aTappedMessageCarriesItsMessage() throws {
    let tap = try #require(PushTap(category: MessagePush.category, info: ["ctx": "c", "computerId": "mac", "botId": "r", "entryId": "e1"]))
    #expect(tap.isMessage && tap.entryId == "e1")
    #expect(PushTap(category: MessagePush.category, info: ["botId": "r"]) == nil)
    // A kind this app doesn't know still opens its chat.
    #expect(PushTap(category: "later", info: ["ctx": "c", "computerId": "mac", "botId": "r"])?.botId == "r")
}
