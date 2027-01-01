import Foundation
import SwiftUI
import Testing
@testable import KithKit
@testable import KithUI

// Cards and the working line in a group with people, and who the @ list of one offers.

private func entry(_ id: String, _ kind: String, at: Int64, _ edit: (inout EntryData) -> Void = { _ in }) -> Entry {
    var data = EntryData()
    edit(&data)
    return Entry(id: id, seq: at, botId: "room", rev: 1, kind: kind, turn: 1, data: data, createdAt: at * 1000, updatedAt: at * 1000)
}

private func reply(_ id: String, _ by: String, at: Int64) -> Entry { entry(id, "agent", at: at) { $0.final = true; $0.author = by; $0.text = "ok" } }
private func card(_ id: String, _ by: String, at: Int64) -> Entry { entry(id, "permission", at: at) { $0.author = by; $0.status = "pending" } }

private func starts(_ items: [ChatItem]) -> [String: Bool] {
    Dictionary(uniqueKeysWithValues: items.compactMap { item in
        guard case let .entry(e, start) = item.kind else { return nil }
        return (e.id, start)
    })
}

@Test func aCardRunsWithItsAgentsMessagesOnlyAmongPeople() {
    let list = [reply("a1", "ada", at: 1), card("c1", "ada", at: 2), reply("a2", "ada", at: 3), card("c2", "remy", at: 4), reply("a3", "ada", at: 5)]
    #expect(starts(ChatItem.build(list, people: true)) == ["a1": true, "c1": false, "a2": false, "c2": true, "a3": true])
    // Elsewhere as before: the message after a card says again who speaks.
    #expect(starts(ChatItem.build(list))["a2"] == true)
    // A pause starts the run again.
    #expect(starts(ChatItem.build([reply("a1", "ada", at: 1), card("c1", "ada", at: 400)], people: true))["c1"] == true)
}

@Test func anInvitedPersonsQuestionRunsWithTheAgentItNames() throws {
    let json = #"{"id":"p","seq":2,"botId":"room","rev":1,"kind":"notice","turn":1,"createdAt":2000,"updatedAt":2000,"data":{"text":"w","notice":"roomCardWaiting","agent":"Coder","state":"waiting","waitingOn":"p_1","card":"q","ask":{"title":"Which?","options":[{"optionId":"a","name":"A","kind":"allow_once"},{"optionId":"b","name":"B","kind":"allow_once"}]}}}"#
    let pointer = try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
    let items = ChatItem.build([reply("a1", "coder", at: 1), pointer], invitee: true, people: true, agentIds: ["Coder": "coder"])
    #expect(starts(items)["p"] == false)
}

@Test func theWorkingLineNamesItsAgentUnlessItFollowsThatAgent() {
    let at = Date(timeIntervalSince1970: 10)
    #expect(!ThreadFeed.workingStartsRun(agent: "ada", after: reply("a", "ada", at: 9), invitee: false, at: at))
    #expect(!ThreadFeed.workingStartsRun(agent: "ada", after: card("c", "ada", at: 9), invitee: false, at: at))
    #expect(ThreadFeed.workingStartsRun(agent: "ada", after: reply("a", "remy", at: 9), invitee: false, at: at))
    #expect(ThreadFeed.workingStartsRun(agent: "ada", after: entry("u", "user", at: 9) { $0.text = "hi" }, invitee: false, at: at))
    #expect(ThreadFeed.workingStartsRun(agent: "ada", after: nil, invitee: false, at: at))
}

@MainActor private func withStore(_ body: (BotStore) throws -> Void) rethrows {
    let suite = "GroupColumnTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "test"),
                         storage: SharedStore.Context(accountID: UUID().uuidString, suite: suite)) { FakeRemote(.connecting) }
    defer { store.retire() }
    try body(store)
}

@MainActor @Test func theListOffersEveryoneButYourselfAndFollowsWhoWroteLast() {
    withStore { store in
        store.myRooms["room"] = HostContract.MyRoom(
            id: "room", name: "Spring menu", agents: ["designer"], agentList: [HostContract.MyRoomAgent(id: "d", name: "designer")],
            ownerName: "Rowan Pike", stay: 1,
            members: [HostContract.MyRoomMember(name: "Rowan Pike", owner: true, you: false),
                      HostContract.MyRoomMember(name: "Ines Duarte", owner: false, you: true, key: "p_1"),
                      HostContract.MyRoomMember(name: "Callum Bright", owner: false, you: false, key: "p_2"),
                      HostContract.MyRoomMember(name: "A guest", owner: false, you: false, key: "p_3")])
        #expect(store.mentionChoices("room").map(\.name) == ["Rowan Pike", "Callum Bright", "designer"])
        store.entries["room"] = [reply("a", "d", at: 1), entry("u", "user", at: 2) { $0.text = "hi" }]
        #expect(store.mentionChoices("room").map(\.name) == ["Rowan Pike", "designer", "Callum Bright"])
    }
}

@MainActor @Test func theOwnersListLeavesOutSomeoneRemovedOrPaused() {
    withStore { store in
        store.roomStays["room"] = [HostContract.RoomPerson(person: "ines", joinedGen: 1),
                                   HostContract.RoomPerson(person: "callum", joinedGen: 2, leftGen: 3),
                                   HostContract.RoomPerson(person: "sam", joinedGen: 4)]
        store.roomPeopleList = [HostPerson(personId: "ines", name: "Ines Duarte", agents: [:], joined: true),
                                HostPerson(personId: "callum", name: "Callum", agents: [:], joined: true),
                                HostPerson(personId: "sam", name: "Sam", agents: [:], joined: true, revoked: true)]
        #expect(store.mentionChoices("room").map(\.name) == ["Ines Duarte"])
    }
}

@Test func onlyWebLinksStayInAnAgentsMarkdown() {
    func links(_ source: String) -> [String] {
        let text = MarkdownText.inline(source, cached: false)
        return text.runs[\.link].compactMap { url, range in url.map { "\(String(text[range].characters)) -> \($0.absoluteString)" } }
    }
    #expect(links("See [their print guide](https://a.example/g).") == ["their print guide -> https://a.example/g"])
    #expect(links("[m](mailto:a@b.example)") == ["m -> mailto:a@b.example"])
    #expect(links("[a@b.example](mailto:a@b.example)") == ["a@b.example -> mailto:a@b.example"])
    #expect(links("At https://a.example/x. Or www.b.example, mail c@d.example") ==
        ["https://a.example/x -> https://a.example/x", "www.b.example -> https://www.b.example"])
    for none in ["[go](javascript:alert(1))", "[f](file:///etc/passwd)", "[\u{200B}](https://a.example)", "`https://a.example`",
                 "<a@b.example>", "mailto:a@b.example"] {
        #expect(links(none).isEmpty, "\(none)")
    }
    // The words show where an address is written as the words of another.
    #expect(links("[https://good.example](https://other.example)") == ["https://good.example -> https://good.example"])
}
