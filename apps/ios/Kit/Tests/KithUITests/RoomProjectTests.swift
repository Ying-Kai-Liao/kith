import Foundation
import KithKit
import Testing
@testable import KithUI

private func room(folder: String?) throws -> Bot {
    let field = folder.map { #","folder":\#($0)"# } ?? ""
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
@Test func theRoomChipShowsOnlyTheOwnerARoomFolderTheHostSent() throws {
    let store = BotStore(computer: randomComputer("Mac"), storage: context().0) { throw CancellationError() }
    // An older host sends no room folder: no chip, no row.
    store.bots["launch"] = try room(folder: nil)
    #expect(store.roomFolder("launch") == nil)

    store.bots["launch"] = try room(folder: #"{"kind":"workspace","name":"Each agent's folder","inherited":true}"#)
    #expect(store.roomFolder("launch")?.inherited == true)
    #expect(store.roomFolder("launch")?.roomLabel == "Each agent's folder")

    store.bots["launch"] = try room(folder: #"{"kind":"project","project":"kith","name":"kith","inherited":false,"missing":true}"#)
    #expect(store.roomFolder("launch")?.roomLabel == "kith")
    #expect(store.roomFolder("launch")?.roomIcon == "exclamationmark.triangle.fill")

    // A member never gets the pick, whatever the payload says.
    store.hello = try hello(granted: #"[{"agent":"ada","role":"member"}]"#)
    #expect(store.roomFolder("launch") == nil)
}
