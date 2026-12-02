import Foundation
import Testing
@testable import KithKit

private func body(_ json: String) throws -> PersonChatBody { try PersonChatCodec.decodeBody(Data(json.utf8)) }

@Test func anAgentsReplyCarriesItsAuthor() throws {
    let b = try body(#"{"v":1,"text":"Small.","ts":5,"author":{"agent":"architect","name":"architect","ofUser":"user_kai"}}"#)
    #expect(b.author == HostContract.PersonChatAuthor(agent: "architect", name: "architect", ofUser: "user_kai"))
    #expect(b.system == nil)
}

@Test func aJoinLineCarriesItsSystemEvent() throws {
    let b = try body(#"{"v":1,"text":"architect joined","ts":5,"system":{"event":"agentJoined","agent":"architect","name":"architect","by":"owner","level":"ask","ofUser":"user_kai"}}"#)
    #expect(b.system?.event == "agentJoined")
    #expect(b.system?.level == "ask")
}

@Test func anOldBodyHasNeitherAuthorNorSystem() throws {
    let b = try body(#"{"v":1,"text":"hi","ts":5}"#)
    #expect(b == PersonChatBody(text: "hi", ts: 5))
}

@Test func anAuthorIsTrustedOnlyWhenItIsOfTheSealingSender() throws {
    let b = try body(#"{"v":1,"text":"x","ts":5,"author":{"agent":"architect","name":"architect","ofUser":"user_kai"}}"#)
    #expect(b.trustedAuthor(sender: "user_kai") != nil)
    #expect(b.trustedAuthor(sender: "user_jas") == nil)
}

@Test func aSystemLineIsTrustedOnlyWhenItIsOfTheSealingSender() throws {
    let b = try body(#"{"v":1,"text":"architect joined","ts":5,"system":{"event":"agentJoined","agent":"architect","name":"architect","by":"owner","level":"ask","ofUser":"user_kai"}}"#)
    #expect(b.trustedSystem(sender: "user_kai") != nil)
    #expect(b.trustedSystem(sender: "user_jas") == nil)
}
