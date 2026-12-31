import Testing
@testable import KithKit

private func person(_ id: String, _ name: String) -> MentionList.Choice { .init(id: "person:" + id, name: name, isPerson: true) }
private func agent(_ id: String, _ name: String) -> MentionList.Choice { .init(id: "agent:" + id, name: name, isPerson: false) }

@Test func whoeverWroteLastComesFirstThenPeopleBeforeAgentsInMembersOrder() {
    let people = [person("c", "Callum Bright"), person("i", "Ines Duarte"), person("m", "林美")]
    let agents = [agent("d", "designer"), agent("o", "ops")]
    let order = MentionList.ordered(people: people, agents: agents, written: ["person:c", "agent:d", "person:i", "user"])
    #expect(order.map(\.name) == ["Ines Duarte", "designer", "Callum Bright", "林美", "ops"])
}

@Test func aPersonWithNoNameIsNotListedAndAnAliasCountsAsWriting() {
    let people = [person("a", "A guest"), person("o", "The owner"), .init(id: "person:ines", name: "Ines", isPerson: true, aliases: ["person:p_1"])]
    let order = MentionList.ordered(people: people, agents: [agent("d", "designer")], written: ["agent:d", "person:p_1"])
    #expect(order.map(\.name) == ["Ines", "designer"])
}

@Test func typingNarrowsByTheStartOfAnyPartIgnoringCaseAndAccents() {
    for query in ["", "in", "DU", "duarte", "Ines Du"] { #expect(MentionList.matches("Ines Duarte", query: query), "\(query)") }
    for query in ["nes", "uarte", "x", "Ines Duarte "] { #expect(!MentionList.matches("Ines Duarte", query: query), "\(query)") }
    #expect(MentionList.matches("Zoë Álvarez", query: "alv"))
    #expect(MentionList.matches("Zoe", query: "zoë"))
    #expect(MentionList.matches("Callum Reid-Fitzgerald", query: "fitz"))
    #expect(MentionList.filtered([person("i", "Ines"), person("d", "Ines Duarte")], query: "Ines ") == [])
    #expect(MentionList.filtered([person("i", "Ines")], query: "zz") == [])
}

// The host's `handles` and `mentions` (group.rs).
@Test func aNameThatWouldWakeAnAgentGoesInWithoutTheAt() {
    #expect(MentionList.insertion(person("1", "Alex Chen"), agents: ["Alex"]) == "Alex Chen ")
    #expect(MentionList.insertion(person("1", "Alex Chen"), agents: ["Alex Bot"]) == "Alex Chen ")
    #expect(MentionList.insertion(person("1", "AlexChen"), agents: ["Alex Chen"]) == "AlexChen ")
    #expect(MentionList.insertion(person("1", "Alexa"), agents: ["Alex"]) == "@Alexa ")
    #expect(MentionList.insertion(person("1", "Alex_b"), agents: ["Alex"]) == "@Alex_b ")
    #expect(MentionList.insertion(person("1", "Ines Duarte"), agents: ["designer"]) == "@Ines Duarte ")
    // CJK follows straight on, as the host reads it.
    #expect(MentionList.wakes("@designer看看", agents: ["designer"]))
    // An agent is always inserted as an @.
    #expect(MentionList.insertion(agent("a", "Alex"), agents: ["Alex"]) == "@Alex ")
}
