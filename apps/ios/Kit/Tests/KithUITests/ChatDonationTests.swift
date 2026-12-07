import Foundation
import Intents
import Testing
@testable import KithKit
@testable import KithUI

private func bot(_ id: String, kind: String = "agent", hidden: Bool = false, members: [String] = []) throws -> Bot {
    let json = #"{"id":"\#(id)","name":"Name \#(id)","kind":"\#(kind)","rev":1,"status":"idle","lastAt":0,"hidden":\#(hidden),"members":\#(try encode(members))}"#
    return try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
}

private func encode(_ ids: [String]) throws -> String {
    String(decoding: try JSONEncoder().encode(ids), as: UTF8.self)
}

@Test func theConversationIdMatchesTheIncomingDonations() {
    #expect(ChatDonation.conversation(computerId: "mac", botId: "ada") == "mac/ada")
}

@Test func onlyTheOwnersShownChatsDonate() throws {
    let shown = try bot("a")
    #expect(ChatDonation.shouldDonate(bot: shown, isOwner: true, demo: false))
    #expect(!ChatDonation.shouldDonate(bot: shown, isOwner: false, demo: false))
    #expect(!ChatDonation.shouldDonate(bot: shown, isOwner: true, demo: true))
    #expect(!ChatDonation.shouldDonate(bot: try bot("h", hidden: true), isOwner: true, demo: false))
    #expect(!ChatDonation.shouldDonate(bot: nil, isOwner: true, demo: false))
}

@Test func aChatWithOneAgentHasThatAgentAsRecipient() throws {
    let chat = try bot("a")
    let intent = ChatDonation.intent(chat: chat, members: [], computerId: "mac")
    #expect(intent.conversationIdentifier == "mac/a")
    #expect(intent.speakableGroupName == nil)
    let recipient = try #require(intent.recipients?.first)
    #expect(intent.recipients?.count == 1)
    #expect(recipient.personHandle?.value == "mac/a")
    #expect(recipient.customIdentifier == "a")
    #expect(recipient.displayName == "Name a")
}

@Test func aGroupIsANamedConversationWithItsMembers() throws {
    let group = try bot("g", kind: "group", members: ["a", "b"])
    let intent = ChatDonation.intent(chat: group, members: [try bot("a"), try bot("b")], computerId: "mac")
    #expect(intent.conversationIdentifier == "mac/g")
    #expect(intent.speakableGroupName?.spokenPhrase == "Name g")
    #expect(intent.recipients?.map(\.customIdentifier) == ["a", "b"])
}

@Test func aRoomDonatesOnlyWhenEveryMemberIsTheOwnersOwnAgent() throws {
    let group = try bot("g", kind: "group", members: ["a", "b"])
    let a = try bot("a"), b = try bot("b")
    #expect(ChatDonation.shouldDonate(bot: group, members: [a, b], isOwner: true, demo: false))
    #expect(!ChatDonation.shouldDonate(bot: group, members: [a, nil], isOwner: true, demo: false))
    #expect(!ChatDonation.shouldDonate(bot: group, members: [a, try bot("h", hidden: true)], isOwner: true, demo: false))
    #expect(!ChatDonation.shouldDonate(bot: group, members: [a, b], isOwner: true, demo: false, withPeople: true))
    #expect(!ChatDonation.shouldDonate(bot: try bot("e", kind: "group"), members: [], isOwner: true, demo: false))
}
