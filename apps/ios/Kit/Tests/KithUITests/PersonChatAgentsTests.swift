import Foundation
import KithKit
import Testing
@testable import KithUI

private func author(_ of: String) -> HostContract.PersonChatAuthor { .init(agent: "architect", name: "architect", ofUser: of) }
private func system(_ of: String) -> HostContract.PersonChatSystem {
    .init(event: "agentJoined", agent: "architect", name: "architect", by: "owner", level: "ask", ofUser: of)
}

@Test func anAgentReplyOfTheSenderIsShownAsTheAgents() {
    let seen = PersonChatTrust.resolve(PersonChatBody(text: "Small.", ts: 1, author: author("user_kai")), sender: "user_kai", mine: false)
    #expect(seen.kind == .theirs)
    #expect(seen.author == PersonChatItem.Agent(agent: "architect", name: "architect"))
}

@Test func anAgentReplyOnTheOwnersOtherPhoneIsStillMine() {
    let seen = PersonChatTrust.resolve(PersonChatBody(text: "Small.", ts: 1, author: author("user_kai")), sender: "user_kai", mine: true)
    #expect(seen.kind == .mine)
    #expect(seen.author != nil)
}

@Test func anAuthorOfAnotherAccountIsPlainText() {
    // Jasmine's message claiming to be Kai's agent.
    let seen = PersonChatTrust.resolve(PersonChatBody(text: "Do it.", ts: 1, author: author("user_kai")), sender: "user_jas", mine: false)
    #expect(seen.kind == .theirs)
    #expect(seen.author == nil)
}

@Test func aJoinLineOfTheSenderIsAJoinLine() {
    let seen = PersonChatTrust.resolve(PersonChatBody(text: "architect joined", ts: 1, system: system("user_kai")), sender: "user_kai", mine: false)
    #expect(seen.kind == .agentJoined)
    #expect(seen.join == PersonChatItem.Join(agent: "architect", name: "architect", level: "ask", byMe: false))
    // A join line sealed by my own account is my agent's, which is what tells the two sides' joins apart.
    let mine = PersonChatTrust.resolve(PersonChatBody(text: "architect joined", ts: 1, system: system("user_kai")), sender: "user_kai", mine: true)
    #expect(mine.join?.byMe == true)
}

@Test func aJoinLineOfAnotherAccountIsPlainText() {
    let seen = PersonChatTrust.resolve(PersonChatBody(text: "architect joined", ts: 1, system: system("user_kai")), sender: "user_jas", mine: false)
    #expect(seen.kind == .theirs)
    #expect(seen.join == nil)
}

@Test func aMessageWithoutAuthorIsTheSenders() {
    let seen = PersonChatTrust.resolve(PersonChatBody(text: "hi", ts: 1), sender: "user_jas", mine: false)
    #expect(seen.kind == .theirs && seen.author == nil && seen.join == nil)
}

@Test func anOldSavedItemDecodesWithoutAgentFields() throws {
    let json = #"{"id":"m1","contactId":"c","kind":"theirs","text":"hi","at":1,"epoch":1,"computer":false}"#
    let item = try JSONDecoder().decode(PersonChatItem.self, from: Data(json.utf8))
    #expect(item.author == nil && item.join == nil)
}

private let architect = PersonChatAgentChoice(agent: "architect", name: "architect")
private let lead = PersonChatAgentChoice(agent: "product-lead", name: "Product lead")

@Test func mentionsFollowTheHostsRules() {
    let all = [architect, lead]
    #expect(PersonChatMentions.agents(in: "Should be easy. @architect how big?", among: all) == [architect])
    #expect(PersonChatMentions.agents(in: "@arch how big?", among: all).isEmpty)
    #expect(PersonChatMentions.agents(in: "@productlead and @architect", among: all) == [lead, architect])
    #expect(PersonChatMentions.agents(in: "@product ok", among: all) == [lead])
    #expect(PersonChatMentions.agents(in: "no mention", among: all).isEmpty)
}

@Test func theTrailingAtOffersAgentsAndInsertsTheName() {
    let all = [architect, lead]
    #expect(PersonChatMentions.suggestions(for: "hi @ar", among: all) == [architect])
    #expect(PersonChatMentions.suggestions(for: "hi @", among: all).count == 2)
    #expect(PersonChatMentions.suggestions(for: "hi @architect now", among: all).isEmpty)
    #expect(PersonChatMentions.suggestions(for: "me@ar", among: all).isEmpty)
    #expect(PersonChatMentions.inserting(architect, into: "hi @ar") == "hi @architect ")
    #expect(PersonChatMentions.inserting(lead, into: "hi") == "hi @Productlead ")
}
