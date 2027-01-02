import Foundation
@testable import KithKit
import Testing
@testable import KithUI

private let house = RoomAgent(id: "house", name: "house")
private let finance = RoomAgent(id: "finance", name: "finance")
private let agents = [house, finance]
private func person(_ id: String, _ name: String, _ held: [String], revoked: Bool = false, seen: Int64? = nil) -> HostPerson {
    HostPerson(personId: id, name: name, agents: Dictionary(uniqueKeysWithValues: held.map { ($0, InviteRole.guest) }), joined: true,
               devices: seen.map { [HostPersonDevice(key: id, lastSeenAt: $0)] } ?? [], revoked: revoked)
}
private let ines = person("ines", "Ines Duarte", ["house"])
private let ben = person("ben", "Ben", ["house", "finance"])

@Suite struct NewGroupRulesTests {
    @Test func oneRequestIdOverEveryTryOfTheSameCreate() {
        var n = 0
        let id = { n += 1; return "id-\(n)" }
        let first = GroupRequest.next(nil, members: ["a", "b"], name: "Launch", newId: id)
        #expect(GroupRequest.next(first, members: ["b", "a"], name: "Launch", newId: id).id == first.id)
        #expect(GroupRequest.next(first, members: ["a"], name: "Launch", newId: id).id != first.id)
        #expect(GroupRequest.next(first, members: ["a", "b"], name: "Other", newId: id).id != first.id)
        // The host takes letters, digits and dashes, at most 64.
        let real = GroupRequest.next(nil, members: [], name: "").id
        #expect(real.count <= 64 && real.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") })
    }

    @Test func theDraftCarriesTheRequestIdOnlyWhenThereIsOne() throws {
        #expect(!String(decoding: try JSONEncoder().encode(GroupDraft(name: "A", members: ["a"])), as: UTF8.self).contains("requestId"))
        #expect(String(decoding: try JSONEncoder().encode(GroupDraft(name: "A", members: ["a"], requestId: "r1")), as: UTF8.self).contains(#""requestId":"r1""#))
    }

    @Test func aComputerThatDoesNotSayItKnowsTheIdOffersNoPeople() throws {
        let base = #""hostId":"h1","name":"Mac","version":"0.1.0","os":"macos","rev":4"#
        #expect(try JSONDecoder().decode(Hello.self, from: Data("{\(base)}".utf8)).newGroupPeople == nil)
        #expect(try JSONDecoder().decode(Hello.self, from: Data("{\(base),\"newGroupPeople\":true}".utf8)).newGroupPeople == true)
    }

    @Test func aGrantIsAddedToWhatThePersonHasNowAndGivesOnlyWhatTheRowNamed() {
        let j = NewGroupLogic.joining([ines], agents: agents, roles: ["ines": .member])[0]
        #expect(j.gives == [finance] && j.step == .give)
        #expect(NewGroupLogic.rolesToGive(person("ines", "Ines", ["house", "writer"]), j) == ["house": .guest, "writer": .guest, "finance": .member])
        // house was taken back after the row was drawn: it was not named, so it stays taken back.
        #expect(NewGroupLogic.rolesToGive(person("ines", "Ines", []), j) == ["finance": .member])
        #expect(NewGroupLogic.rolesToGive(person("ines", "Ines", ["finance"]), j) == nil)
    }

    @Test func thePickerLeavesOutRevokedPeopleAndPutsTheOnesSeenLastFirst() {
        let list = [person("a", "A", [], seen: 1), person("b", "B", [], seen: 5), person("r", "R", [], revoked: true, seen: 9), person("c", "C", [])]
        #expect(NewGroupLogic.pickable(list).map(\.personId) == ["b", "a", "c"])
    }

    @Test func theWords() {
        #expect(NewGroupLogic.suggestedName(["finance"]) == "finance group")
        #expect(NewGroupLogic.suggestedName(["finance", "house"]) == "finance, house")
        #expect(NewGroupLogic.getsLine([finance]) == "Gets finance")
        #expect(NewGroupLogic.lacksLine(agents) == "Doesn't have house and finance")
        #expect(NewGroupLogic.peopleNote(picked: [ines], agents: agents, link: false)
            == "Ines can then use finance in a 1:1 too. People see only what's said after joining. Every card comes to you.")
        #expect(NewGroupLogic.peopleNote(picked: [], agents: agents, link: false) == nil)
    }
}

private actor FakeHost: NewGroupHost {
    var calls: [String] = []
    var failing: Set<String>
    init(failing: Set<String> = []) { self.failing = failing }

    func heal() { failing = []; calls = [] }
    private func refuse(_ what: String) throws { if failing.contains(what) { throw HostError.unreachable } }

    func people() async throws -> [HostPerson] { [ines, ben] }
    func setPersonAccess(personId: String, agents: [String: InviteRole]?, projects: [String]?) async throws {
        try refuse("give")
        calls.append("access \(personId) \((agents ?? [:]).keys.sorted().joined(separator: ","))")
    }
    func addRoomPerson(room: String, person: String) async throws {
        try refuse("add \(person)")
        calls.append("add \(room) \(person)")
    }
    func inviteNewPerson(to room: String, agents: [String: InviteRole]) async throws -> CreatedInvite {
        try refuse("link")
        calls.append("invite \(room) \(agents.keys.sorted().joined(separator: ","))")
        return CreatedInvite(inviteId: "i1", link: "https://kith.example/join#t", expiresAt: 0, personId: nil)
    }
}

@MainActor @Suite struct NewGroupStoreTests {
    private func store(_ host: FakeHost, people: [HostPerson] = [ines, ben], link: InviteRole? = nil) -> NewGroupStore {
        NewGroupStore(room: "room-1", people: people, agents: agents, roles: [:], link: link, host: { host }, hostName: { "Studio Mac" })
    }

    @Test func everyoneIsGivenWhatTheRowNamedAndAddedToThisGroup() async {
        let host = FakeHost()
        let made = store(host, link: .guest)
        await made.run()
        #expect(await host.calls == ["access ines finance,house", "add room-1 ines", "add room-1 ben", "invite room-1 finance,house"])
        #expect(made.card == nil)
        #expect(made.showingLink)
        made.showingLink = false
        #expect(made.linkWaiting != nil)
        made.finishLink()
        #expect(made.linkWaiting == nil)
    }

    @Test func aFailedGiveLeavesThatPersonOutAndSaysSoAndTryAgainRepeatsOnlyThat() async {
        let host = FakeHost(failing: ["give"])
        let made = store(host)
        await made.run()
        #expect(await host.calls == ["add room-1 ben"])
        #expect(made.card == NotInCard(title: "Ines isn't in the group yet", lines: ["Couldn't give Ines finance. Studio Mac didn't answer."]))
        await host.heal()
        await made.run()
        #expect(await host.calls == ["access ines finance,house", "add room-1 ines"])
        #expect(made.card == nil)
    }

    @Test func aFailedAddKeepsTheAgentAndDoesNotGiveItTwice() async {
        let host = FakeHost(failing: ["add ines"])
        let made = store(host, people: [ines])
        await made.run()
        #expect(made.card?.lines == ["Ines can use finance now, but couldn't join."])
        await host.heal()
        await made.run()
        #expect(await host.calls == ["add room-1 ines"])
    }

    @Test func aLinkThatCouldNotBeMadeIsTriedAgainAndClosingTheCardDropsIt() async {
        let host = FakeHost(failing: ["link"])
        let made = store(host, people: [], link: .member)
        await made.run()
        #expect(made.card == NotInCard(title: "Couldn't make the invite link", lines: ["Studio Mac didn't answer."]))
        made.dismiss()
        await host.heal()
        await made.run()
        #expect(await host.calls.isEmpty)
    }
}
