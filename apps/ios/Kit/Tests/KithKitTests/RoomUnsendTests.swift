import Foundation
import Testing
@testable import KithKit

// Unsend in a group room: 600 s from createdAt, own sent messages only (serve/contract/host/contract.json `unsend`).

private let sentAt: Int64 = 1_000_000_000_000
private func at(_ seconds: TimeInterval) -> Date { Date(milliseconds: sentAt).addingTimeInterval(seconds) }

private func message(id: String = "e1", kind: String = "user", status: String? = "sent", configure: (inout EntryData) -> Void = { _ in }) -> Entry {
    var data = EntryData()
    data.text = "hello"
    data.status = status
    configure(&data)
    return Entry(id: id, seq: 1, botId: "room", rev: 1, kind: kind, turn: 1, data: data, createdAt: sentAt, updatedAt: sentAt)
}

@Test func theWindowIsTheContractsSixHundredSeconds() {
    #expect(RoomUnsend.windowSeconds == 600)
}

@Test func anOwnSentMessageOffersUnsendInsideTheWindowOnly() {
    let own = message()
    #expect(RoomUnsend.canUnsend(own, inGroupRoom: true, now: at(0)))
    #expect(RoomUnsend.canUnsend(own, inGroupRoom: true, now: at(599)))
    #expect(!RoomUnsend.canUnsend(own, inGroupRoom: true, now: at(600)))
    #expect(!RoomUnsend.canUnsend(own, inGroupRoom: true, now: at(3600)))
}

@Test func aMembersOwnMessageCarriesAPersonSenderAndStillOffersUnsend() throws {
    let json = #"{"text":"hi","status":"sent","clientNonce":"n1","sender":{"name":"Jasmine"}}"#
    let data = try JSONDecoder().decode(EntryData.self, from: Data(json.utf8))
    let own = Entry(id: "e2", seq: 2, botId: "room", rev: 2, kind: "user", turn: 1, data: data, createdAt: sentAt, updatedAt: sentAt)
    #expect(RoomUnsend.canUnsend(own, inGroupRoom: true, now: at(30)))
}

@Test func othersAndAgentsAreNeverOffered() {
    #expect(!RoomUnsend.canUnsend(message(configure: { $0.sender = EntrySender(botId: "outside") }), inGroupRoom: true, now: at(1)))
    #expect(!RoomUnsend.canUnsend(message(configure: { $0.prompter = EntryPrompter(kind: "person", name: "Jasmine") }), inGroupRoom: true, now: at(1)))
    #expect(!RoomUnsend.canUnsend(message(kind: "agent"), inGroupRoom: true, now: at(1)))
}

@Test func onlyASentMessageOffersIt() {
    #expect(!RoomUnsend.canUnsend(message(status: "sending"), inGroupRoom: true, now: at(1)))
    #expect(!RoomUnsend.canUnsend(message(id: "local-n1", status: "sent"), inGroupRoom: true, now: at(1)))
    #expect(!RoomUnsend.canUnsend(message(status: "failed"), inGroupRoom: true, now: at(1)))
    #expect(!RoomUnsend.canUnsend(message(status: "cancelled"), inGroupRoom: true, now: at(1)))
    #expect(!RoomUnsend.canUnsend(message(status: "unsent"), inGroupRoom: true, now: at(1)))
    #expect(!RoomUnsend.canUnsend(message(status: nil), inGroupRoom: true, now: at(1)))
}

@Test func aOneToOneChatKeepsTheQueuedOnlyUnsend() {
    #expect(!RoomUnsend.canUnsend(message(), inGroupRoom: false, now: at(1)))
}

@Test func anUnsentRowIsTheTombstoneAndSaysSoInThePreview() {
    let gone = message(status: "unsent") { $0.text = "" }
    #expect(RoomUnsend.isUnsent(gone))
    #expect(!RoomUnsend.isUnsent(message()))
    #expect(!RoomUnsend.isUnsent(message(kind: "agent", status: "unsent")))
    #expect(RoomUnsend.preview(last: gone) == "Message unsent")
    #expect(RoomUnsend.preview(last: message()) == nil)
    #expect(RoomUnsend.preview(last: nil) == nil)
}

@Test func anUnknownStatusDecodesWithoutCrashing() throws {
    let data = try JSONDecoder().decode(EntryData.self, from: Data(#"{"status":"from-a-newer-host"}"#.utf8))
    #expect(data.status == "from-a-newer-host")
    #expect(!RoomUnsend.isUnsent(Entry(id: "e", seq: 1, botId: "room", rev: 1, kind: "user", turn: 1, data: data, createdAt: 0, updatedAt: 0)))
}
