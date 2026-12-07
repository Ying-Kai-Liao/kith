import Foundation
import Testing
@testable import KithKit

private let aCode = "AbCdEfGhIjKlMnOpQrSt_-"

private func parse(_ text: String, scheme: String = "kith") -> String? {
    URL(string: text).flatMap { ContactLink.code(in: $0, scheme: scheme) }
}

@Test func aPageLinkCarriesItsCode() {
    #expect(parse("https://kithbot.app/p/\(aCode)") == aCode)
    #expect(parse("https://KithBot.app/p/\(aCode)") == aCode)
}

@Test func aTrailingSlashAndQueryJunkAreIgnored() {
    #expect(parse("https://kithbot.app/p/\(aCode)/") == aCode)
    #expect(parse("https://kithbot.app/p/\(aCode)?utm_source=x&code=other") == aCode)
    #expect(parse("https://kithbot.app/p/\(aCode)#t=frag") == aCode)
}

@Test func theAppSchemeCarriesItsCodeInTheQuery() {
    #expect(parse("kith://contact?code=\(aCode)") == aCode)
    #expect(parse("kith-dev://contact?code=\(aCode)", scheme: "kith-dev") == aCode)
    #expect(parse("kith-dev://contact?code=\(aCode)") == nil, "another build's scheme")
    #expect(parse("kith://contact") == nil)
    #expect(parse("kith://invite?code=\(aCode)") == nil)
}

@Test func aWrongHostOrAnOddCodeIsNotACode() {
    #expect(parse("https://example.com/p/\(aCode)") == nil)
    #expect(parse("https://kithbot.app/p/short") == nil)
    #expect(parse("https://kithbot.app/p/\(aCode)x") == nil)
    #expect(parse("https://kithbot.app/p/\(aCode)/extra") == nil)
    #expect(parse("https://kithbot.app/p/") == nil)
    #expect(parse("https://kithbot.app/p/AbCdEfGhIjKlMnOpQrS+/=") == nil)
}

@Test func invitesAreNotContactLinks() {
    let invite = URL(string: "https://kithbot.app/i/comp_1/inv_abc#t=abcdefgh12345678")!
    #expect(ContactLink.code(in: invite, scheme: "kith") == nil)
    #expect(!ContactLink.isPageLink(invite))
    #expect(InviteLink.isPageLink(invite))
    let page = URL(string: "https://kithbot.app/p/\(aCode)")!
    #expect(ContactLink.isPageLink(page))
    #expect(!InviteLink.isPageLink(page))
}

@Test func aPastedContactLinkMustBeAKithbotPageLink() {
    #expect(ContactLink.pasted("  https://kithbot.app/p/\(aCode)\n")?.absoluteString == "https://kithbot.app/p/\(aCode)")
    for text in ["https://example.com/p/\(aCode)", "https://kithbot.app/p/short", "kith://contact?code=\(aCode)", "hello", "https://kithbot.app/i/a/b#t=abcdefgh", ""] {
        #expect(ContactLink.pasted(text) == nil, "\(text)")
    }
}

private func body(_ json: String) throws -> PersonChatBody { try PersonChatCodec.decodeBody(Data(json.utf8)) }

@Test func aContactAddedLineCarriesItsEventAndHowItWasAdded() throws {
    let b = try body(#"{"v":1,"text":"Ben added you","ts":5,"system":{"event":"contactAdded","ofUser":"user_ben","via":"scan"}}"#)
    #expect(b.system == nil)
    #expect(b.share?.event == .contactAdded)
    #expect(b.share?.via == "scan")
    #expect(b.trustedShare(sender: "user_ben") != nil)
    #expect(b.trustedShare(sender: "user_kai") == nil, "believed only when ofUser is the sealing sender")
}

@Test func anAgentJoinedLineIsStillItsOwnShape() throws {
    let b = try body(#"{"v":1,"text":"architect joined","ts":5,"system":{"event":"agentJoined","agent":"architect","name":"architect","by":"owner","level":"ask","ofUser":"user_kai"}}"#)
    #expect(b.system?.event == "agentJoined")
}
