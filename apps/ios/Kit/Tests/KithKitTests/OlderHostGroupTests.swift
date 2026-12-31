import Foundation
import Testing
@testable import KithKit

// The app ships before the computer is updated: what such a computer sends has no member keys, no photos or skies, no
// person key on older lines and no join or leave lines for an invited person.

private func decode<T: Decodable>(_ json: String) throws -> T { try JSONDecoder().decode(T.self, from: Data(json.utf8)) }

private func entry(_ id: String, _ data: String) throws -> Entry {
    try decode(#"{"id":"\#(id)","seq":1,"botId":"room","rev":1,"kind":"user","turn":1,"createdAt":1,"updatedAt":1,"data":\#(data)}"#)
}

@Test func anOlderHostsGroupKeepsItsNamesAndOffersNoIdOrAddress() throws {
    let room: HostContract.MyRoom = try decode(#"""
    {"id":"room","name":"Spring menu","agents":["Alex","designer"],"ownerName":"Rowan Pike","stay":1,"members":[
      {"name":"Rowan Pike","owner":true,"you":false},{"name":"Ines Duarte","owner":false,"you":true},
      {"name":"Callum Bright","owner":false,"you":false},{"name":"Alex Chen","owner":false,"you":false},
      {"name":"A guest","owner":false,"you":false},{"name":"guest-1a2b3c","owner":false,"you":false},
      {"name":"sam@mail.example","owner":false,"you":false},{"name":"p_0123456789abcdef","owner":false,"you":false}]}
    """#)
    let people = MentionList.people(of: room)
    let choices = MentionList.ordered(people: people, agents: [], written: [])
    #expect(choices.map(\.name) == ["Rowan Pike", "Callum Bright", "Alex Chen"])

    // What a pick types is plain words to that computer, and wakes no agent of the room.
    let agents = MemberRoomLogic.agentNames(room)
    for choice in choices {
        let typed = MentionList.insertion(choice, agents: agents)
        #expect(!MentionList.wakes(typed, agents: agents), "\(typed)")
        #expect(typed.contains(choice.name))
    }

    // The lines it holds keep the names they show today, and an owner's list names nobody it has no name for.
    let old = try entry("e1", #"{"text":"hi","status":"sent","sender":{"name":"Callum Bright"}}"#)
    #expect(old.postingPerson(invitee: true, owner: "Rowan Pike", known: { _ in nil })?.name == "Callum Bright")
    let keyed = try entry("e2", #"{"text":"hi","status":"sent","sender":{"person":"ines","name":"Ines Duarte"}}"#)
    #expect(keyed.data.sender?.sky == nil)
    #expect(keyed.postingPerson(invitee: false, owner: "Rowan Pike", known: { _ in nil })?.name == "Ines Duarte")
    let owners = MentionList.people(stays: [RoomStay(person: "ines", joinedGen: 1), RoomStay(person: "gone", joinedGen: 2)], list: [],
                                    name: { $0 == "ines" ? "Ines Duarte" : nil })
    #expect(owners.map(\.name) == ["Ines Duarte"])
}
