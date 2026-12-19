import Foundation
import Testing

@testable import KithKit

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

private func bot(_ json: String) throws -> Bot { try decode(Bot.self, json) }

@Test func anAgentStoredUnderItsHqAgentNameKeepsItsFaceAndName() throws {
    let lookup = KithAgentLookup([
        try bot(#"{"id":"bot_1","name":"Personal","kind":"agent","hqAgent":"personal"}"#),
        try bot(#"{"id":"ada","name":"Ada","kind":"agent","hqAgent":"coder"}"#),
        try bot(#"{"id":"room","name":"Room","kind":"group","hqAgent":"personal"}"#),
    ])
    #expect(lookup.bot(id: "ada")?.name == "Ada", "by bot id first")
    #expect(lookup.bot(id: "personal")?.id == "bot_1", "then by hqAgent")
    #expect(lookup.bot(id: "b9", agent: "personal")?.id == "bot_1", "then by the listing's agent name")
    #expect(lookup.bot(id: "nobody") == nil)
    let listing = try decode(KithScheduleListing.self, #"{"schedules":[{"id":"j","cron":"0 9 * * *","agent":"personal","botId":"personal"}]}"#)
    let groups = KithScheduleGroup.group(listing, lookup: lookup)
    #expect(groups.map(\.title) == ["Personal"], "the display name, not the raw lowercase id")
}

@Test func builtInAgentsGetNoSectionAndNoError() throws {
    let lookup = KithAgentLookup([
        try bot(#"{"id":"scratch","name":"Quick chats","kind":"agent","hqAgent":"scratch","builtin":true}"#),
        try bot(#"{"id":"ada","name":"Ada","kind":"agent","hqAgent":"ada"}"#),
        try bot(#"{"id":"old","name":"Old","kind":"agent"}"#),
    ])
    let listing = try decode(KithScheduleListing.self, #"{"schedules":[{"id":"j","cron":"0 9 * * *","agent":"ada","botId":"ada"}],"errors":{"scratch":"no","zed":"kith failed","old":"x"}}"#)
    let groups = KithScheduleGroup.group(listing, lookup: lookup)
    #expect(groups.map(\.id) == ["ada", "old", "zed"], "an unknown agent's or older bot's error still shows")
    #expect(groups.first { $0.id == "zed" }?.error == "kith failed")
    #expect(try bot(#"{"id":"x"}"#).builtin == false, "a bot with no flag is not built in")
}

@Test func anAgentWhoseRoutinesCouldNotBeReadGoesLast() throws {
    let job = try decode(KithSchedule.self, #"{"id":"j","cron":"0 9 * * *"}"#)
    let broken = KithScheduleGroup(id: "a", title: "A", schedules: [], error: "x")
    let fine = KithScheduleGroup(id: "z", title: "Z", schedules: [job])
    #expect(KithScheduleGroup.busiestFirst([broken, fine]).map(\.id) == ["z", "a"])
}

@Test func theHqAgentFallbacksPreferTheOwnersBotOverAPersonsChat() throws {
    let lookup = KithAgentLookup([
        try bot(#"{"id":"chat","name":"Chat","kind":"agent","hqAgent":"personal","welcome":{"ownerName":"Sam","items":[],"starters":[]}}"#),
        try bot(#"{"id":"hid","name":"Hid","kind":"agent","hqAgent":"personal","hidden":true}"#),
        try bot(#"{"id":"own","name":"Own","kind":"agent","hqAgent":"personal"}"#),
    ])
    #expect(lookup.bot(id: "personal")?.id == "own")
    #expect(lookup.bot(id: "x", agent: "personal")?.id == "own")
    #expect(lookup.bot(id: "chat")?.id == "chat", "an exact bot id is unchanged")
}
