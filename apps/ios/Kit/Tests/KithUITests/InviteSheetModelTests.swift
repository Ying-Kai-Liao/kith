import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private actor Sent {
    var invites: [(name: String?, personId: String?, agents: [String: InviteRole])] = []
    func add(_ name: String?, _ personId: String?, _ agents: [String: InviteRole]) { invites.append((name, personId, agents)) }
    var access: [(personId: String, agents: [String: InviteRole]?, projects: [String]?)] = []
    func addAccess(_ personId: String, _ agents: [String: InviteRole]?, _ projects: [String]?) { access.append((personId, agents, projects)) }
}

private struct FakeHost: PeopleHost {
    let sent: Sent
    var held: [HostPerson] = []
    func people() async throws -> [HostPerson] { held }
    func invites() async throws -> [HostInvite] { [] }
    func createInvite(name: String?, personId: String?, agents: [String: InviteRole]) async throws -> CreatedInvite {
        await sent.add(name, personId, agents)
        return CreatedInvite(inviteId: "i", link: "https://example.test/join#x", expiresAt: 0, personId: personId ?? "new")
    }
    func revokeInvite(_ inviteId: String) async throws {}
    func setPersonAccess(personId: String, agents: [String: InviteRole]?, projects: [String]?) async throws {
        await sent.addAccess(personId, agents, projects)
    }
    func revokePerson(_ personId: String) async throws {}
    func unrevokePerson(_ personId: String) async throws {}
    func audit(since: Date?, personId: String?) async throws -> [AuditRow] { [] }
    func projectList() async throws -> [HQProject] { [HQProject(id: "notes")] }
}

private let helper = RoomAgent(id: "helper", name: "Helper")
private let writer = RoomAgent(id: "writer", name: "Writer")
private let studio = InviteSheetModel.Room(id: "studio", name: "Studio", agents: [helper, writer])

@MainActor
private func model(held: [HostPerson] = [], prefill: InvitePrefill = InvitePrefill(), rooms: [InviteSheetModel.Room] = [studio],
                   sent: Sent = Sent(), online: Bool = true) async -> InviteSheetModel {
    let people = PeopleStore(host: { FakeHost(sent: sent, held: held) })
    await people.load()
    return InviteSheetModel(people: people, offered: [helper, writer], rooms: rooms, prefill: prefill, online: online)
}

@MainActor @Suite struct InviteSheetModelTests {
    @Test func emptyStartsWithNothingOnAndCannotCreate() async {
        let m = await model()
        #expect(m.roles.isEmpty && m.ticked.isEmpty && !m.canCreate)
        m.setAgent("helper", on: true)
        #expect(m.canCreate)
    }

    @Test func aNewPersonHasNoNameAndIsCalledSomeoneNew() async {
        let m = await model(prefill: .agent("helper"))
        #expect(m.who == "Someone new")
        #expect(m.request == InviteRequest(personId: nil, agents: ["helper": .guest], rooms: []))
    }

    @Test func aPresetRoomTicksItAndSwitchesItsAgentsOnAsCanAsk() async {
        let m = await model(prefill: InvitePrefill(rooms: ["studio"]))
        #expect(m.request == InviteRequest(personId: nil, agents: ["helper": .guest, "writer": .guest], rooms: ["studio"]))
    }

    @Test func switchingARoomsAgentOffBlocksCreateAndSaysWhy() async {
        let sent = Sent()
        let m = await model(prefill: InvitePrefill(rooms: ["studio"]), sent: sent)
        m.roles["helper"] = .member
        m.setAgent("writer", on: false)
        #expect(m.roomBlock == "Studio needs Writer")
        #expect(!m.canCreate)
        await m.create()
        #expect(await sent.invites.isEmpty && m.created == nil && m.updated == nil)
        // Levels ride along, and switching it back on frees Create with the room still asked.
        m.setAgent("writer", on: true)
        #expect(m.roomBlock == nil && m.canCreate)
        #expect(m.request == InviteRequest(personId: nil, agents: ["helper": .member, "writer": .guest], rooms: ["studio"]))
    }

    @Test func anExistingPersonSendsTheIdAndKeepsWhatTheyHold() async {
        let sam = HostPerson(personId: "sam", name: "Sam", agents: ["helper": .member], joined: true)
        let m = await model(held: [sam], prefill: InvitePrefill(agents: ["writer": .guest], personId: "sam"))
        #expect(m.isHeld("helper") && !m.isHeld("writer"))
        #expect(m.request == InviteRequest(personId: "sam", agents: ["helper": .member, "writer": .guest], rooms: []))
        // A held agent can't be switched off here.
        m.setAgent("helper", on: false)
        #expect(m.roles["helper"] == .member)
    }

    @Test func createSendsTheRequestOnceWithNoNameAndShowsTheResult() async {
        let sent = Sent()
        let m = await model(prefill: .agent("helper"), sent: sent)
        await m.create()
        await m.create()
        let invites = await sent.invites
        #expect(invites.count == 1)
        #expect(invites[0].name == nil && invites[0].personId == nil && invites[0].agents == ["helper": .guest])
        #expect(m.created?.inviteId == "i")
    }

    @Test func offlineNeverCreates() async {
        let sent = Sent()
        let m = await model(prefill: .agent("helper"), sent: sent, online: false)
        #expect(!m.canCreate)
        await m.create()
        #expect(await sent.invites.isEmpty)
    }

    @Test func theResultOfANewPersonNamesTheRoomWithoutAName() async {
        let m = await model(prefill: InvitePrefill(rooms: ["studio"]))
        await m.create()
        #expect(m.joinsLine == "Studio gets a new person when the link is used.")
    }

    @Test func theResultOfANamedPersonNamesTheRoomTheyJoin() async {
        let jo = HostPerson(personId: "jo", name: "Jo", agents: ["helper": .guest], joined: false)
        let m = await model(held: [jo], prefill: InvitePrefill(rooms: ["studio"], personId: "jo"))
        await m.create()
        #expect(m.joinsLine == "Jo joins Studio when Jo accepts.")
    }

    @Test func aPersonWhoJoinedGetsAccessDirectlyNotANewLink() async {
        let sent = Sent()
        let sam = HostPerson(personId: "sam", name: "Sam", agents: ["helper": .member], projects: ["old"], joined: true)
        let m = await model(held: [sam], prefill: InvitePrefill(agents: ["writer": .guest], personId: "sam"), sent: sent)
        await m.create()
        #expect(await sent.invites.isEmpty)
        let access = await sent.access
        #expect(access.count == 1)
        #expect(access[0].personId == "sam" && access[0].agents == ["helper": .member, "writer": .guest])
        #expect(m.updated == "sam" && m.created == nil)
    }

    @Test func aPersonStillPendingGetsAFreshLink() async {
        let sent = Sent()
        let jo = HostPerson(personId: "jo", name: "Jo", agents: ["helper": .guest], joined: false)
        let m = await model(held: [jo], prefill: InvitePrefill(agents: ["writer": .guest], personId: "jo"), sent: sent)
        await m.create()
        let invites = await sent.invites
        #expect(invites.count == 1 && invites[0].personId == "jo")
        #expect(await sent.access.isEmpty)
        #expect(m.created != nil && m.updated == nil)
    }
}
