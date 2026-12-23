import Foundation
import KithKit
import Testing
@testable import KithUI

private func room(project: String?) throws -> Bot {
    let field = project.map { #","project":"\#($0)""# } ?? ""
    return try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"launch","name":"Launch page","kind":"group","rev":1,"members":["ada","remy"]\#(field)}"#.utf8))
}

private func hello(granted: String?) throws -> Hello {
    let base = #""hostId":"h1","name":"Mac","version":"0.1.0","protocol":1,"minProtocol":1,"os":"macos","rev":4"#
    let extra = granted.map { #","grantedAgents":\#($0)"# } ?? ""
    return try JSONDecoder().decode(Hello.self, from: Data("{\(base)\(extra)}".utf8))
}

@Test func confirmNamesUpToThreeAgentsThenHowManyMore() {
    #expect(RoomProjectText.confirmTitle("kith") == "Switch the room to kith?")
    #expect(RoomProjectText.confirmTitle(nil) == "Switch the room to each agent's folder?")
    #expect(RoomProjectText.confirmBody(["Ada"]) == "Ada start fresh sessions there. The messages stay; anything running stops.")
    #expect(RoomProjectText.joined(["Ada", "Remy"]) == "Ada and Remy")
    #expect(RoomProjectText.joined(["Ada", "Remy", "Sol"]) == "Ada, Remy and Sol")
    #expect(RoomProjectText.joined(["Ada", "Remy", "Sol", "Ivy", "Max"]) == "Ada, Remy, Sol and 2 more")
    #expect(RoomProjectText.confirmBody([]).hasPrefix("The agents here start fresh sessions"))
}

@MainActor
@Test func theRoomChipComesFromTheGroupProjectForTheOwnerOnly() throws {
    let store = BotStore(computer: randomComputer("Mac"), storage: context().0) { throw CancellationError() }
    // No project: each agent's folder, muted.
    store.bots["launch"] = try room(project: nil)
    #expect(store.roomFolder("launch")?.inherited == true)
    #expect(store.roomFolder("launch")?.roomLabel == "Each agent's folder")

    // A pick, before the projects load: shown plain.
    store.bots["launch"] = try room(project: "kith")
    #expect(store.roomFolder("launch")?.roomLabel == "kith")
    #expect(store.roomFolder("launch")?.missing == false)

    // A project this computer doesn't list, or whose folder is gone: the warning.
    store.knownProjects = [HQProject(id: "kith", path: "/h/kith"), HQProject(id: "moved", path: "/h/moved", exists: false)]
    #expect(store.roomFolder("launch")?.missing == false)
    store.bots["launch"] = try room(project: "gone")
    #expect(store.roomFolder("launch")?.roomIcon == "exclamationmark.triangle.fill")
    store.bots["launch"] = try room(project: "moved")
    #expect(store.roomFolder("launch")?.missing == true)

    // A member never gets the pick, whatever the payload says.
    store.hello = try hello(granted: #"[{"agent":"ada","role":"member"}]"#)
    #expect(store.roomFolder("launch") == nil)
}

@Test func footerNamesPeopleOnlyWhenSomeoneIsSeated() {
    #expect(RoomProjectText.footer(hasPeople: false) == "Every agent here works in it, and any you add later.")
    #expect(RoomProjectText.footer(hasPeople: true).hasPrefix("Every agent here works in it. People in the group can use it too"))
    #expect(RoomProjectText.footer(hasPeople: true).hasSuffix("while in the group."))
}

@Test func joiningNoteNamesTheProjectOnlyWhenOneIsSet() {
    #expect(RoomPeopleStore.joiningNote(project: nil) == "People see only what's said after joining. Every card comes to you.")
    #expect(RoomPeopleStore.joiningNote(project: "") == RoomPeopleStore.joiningNote(project: nil))
    #expect(RoomPeopleStore.joiningNote(project: "kith") == "People see only what's said after joining, and can use kith with your agents. Every card comes to you.")
}
