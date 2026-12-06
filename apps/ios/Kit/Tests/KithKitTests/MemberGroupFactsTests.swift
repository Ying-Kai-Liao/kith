import Foundation
import Testing
@testable import KithKit

// The host facts of #1591 in a group room: a pointer's `reason` and `outcome`, `members`, `addedBy` and the Work topic's
// `lastLineId`. Every field is optional: an older host reads exactly as before (MemberGroupTests).

private let facts = HostContract.MyRoom(
    id: "demo", name: "5 Dec demo", agents: ["coder", "video"],
    agentList: [HostContract.MyRoomAgent(id: "b-coder", name: "coder"), HostContract.MyRoomAgent(id: "b-video", name: "video", addedBy: "you")],
    ownerName: "Kai", stay: 1,
    members: [HostContract.MyRoomMember(name: "Kai", owner: true, you: false), HostContract.MyRoomMember(name: "Jasmine", owner: false, you: true)])
private let granted = [GrantedAgent(agent: "video", name: "video", role: .member), GrantedAgent(agent: "designer", name: "designer", role: .member)]
private var agents: [GroupAgent] { MemberGroupLogic.agents(room: facts, granted: granted) }

private func user(_ text: String, seq: Int64) -> Entry {
    Entry(id: "m\(seq)", seq: seq, botId: "demo", rev: 1, kind: "user", turn: seq, data: EntryData(text: text, clientNonce: "n\(seq)"), createdAt: seq, updatedAt: seq)
}

private func pointer(agent: String = "coder", on: String = "owner", state: String = "waiting", reason: String? = nil, outcome: String? = nil,
                     card: String? = nil) -> Entry {
    var data = EntryData()
    data.notice = "roomCardWaiting"
    data.agent = agent
    data.waitingOn = on
    data.state = state
    data.ownerName = "Kai"
    data.reason = reason
    data.outcome = outcome
    data.card = card
    return Entry(id: "n1", seq: 5, botId: "demo", rev: 1, kind: "notice", turn: 5, data: data, createdAt: 5, updatedAt: 5)
}

private func note(_ p: Entry, entries: [Entry] = []) -> GroupNote? {
    MemberGroupLogic.note(for: p, entries: entries, agents: agents, owner: "Kai")
}

// MARK: reason

@Test func aHoldReasonIsAHoldWithoutHerAtInTheRoom() {
    #expect(note(pointer(reason: "hold"))?.kind == .hold)
}

@Test func anAskReasonIsNeverAHoldEvenWhenHerAtNamedTheAgent() {
    let entries = [user("@coder can the PDF carry our logo?", seq: 1)]
    #expect(note(pointer(reason: "ask"), entries: entries)?.kind == .ownerAsk)
    #expect(note(pointer(reason: "ask"), entries: entries)?.lead == "coder asked Kai")
}

@Test func withoutAReasonTheGuessFromHerAtStays() {
    let entries = [user("@coder can the PDF carry our logo?", seq: 1)]
    #expect(note(pointer(), entries: entries)?.kind == .hold)
    #expect(note(pointer(), entries: [])?.kind == .ownerAsk)
}

// MARK: outcome

@Test func eachOutcomeSaysHowItEndedWithoutNamingAnAnswerToHerThatIsNotHers() {
    #expect(note(pointer(state: "closed", reason: "hold", outcome: "allowed"))?.lead == "coder \u{00B7} Kai said yes, it answers here")
    #expect(note(pointer(state: "closed", reason: "ask", outcome: "allowed"))?.lead == "coder \u{00B7} Kai answered")
    #expect(note(pointer(state: "closed", reason: "hold", outcome: "declined"))?.lead == "coder \u{00B7} Kai said not now")
    #expect(note(pointer(state: "closed", outcome: "expired"))?.lead == "coder \u{00B7} no answer in time")
    #expect(note(pointer(state: "closed", outcome: "closed"))?.lead == "coder \u{00B7} closed")
    #expect(note(pointer(state: "closed", outcome: "closed"))?.waiting == nil)
}

@Test func aClosedPointerWithoutAnOutcomeKeepsTodaysAnswered() {
    #expect(note(pointer(state: "closed"))?.lead == "coder \u{00B7} Kai answered")
}

@Test func herOwnClosedQuestionIsHerAnswerAndAnotherMembersIsNeutral() {
    // The host sends the card to the one a pointer waits on, so a card marks her own.
    #expect(note(pointer(agent: "video", on: "jasmine", state: "closed", reason: "ask", outcome: "allowed", card: "q1"))?.lead == "video \u{00B7} you answered")
    #expect(note(pointer(agent: "video", on: "sam", state: "closed", outcome: "closed"))?.lead == "video \u{00B7} closed")
}

// MARK: members

@Test func theHeaderFollowsTheHostsMembersWithYouForHerEntry() {
    #expect(MemberGroupLogic.subtitle(owner: "Kai", agents: agents, members: facts.members) == "Kai, you, coder, video")
    let more = [HostContract.MyRoomMember(name: "Kai", owner: true, you: false), HostContract.MyRoomMember(name: "Ben", owner: false, you: false),
                HostContract.MyRoomMember(name: "Jasmine", owner: false, you: true)]
    #expect(MemberGroupLogic.subtitle(owner: "Kai", agents: agents, members: more) == "Kai, Ben, you, coder, video")
}

@Test func withoutMembersTheHeaderIsTodays() {
    #expect(MemberGroupLogic.subtitle(owner: "Kai", agents: agents, members: nil) == "Kai, you, coder, video")
    #expect(MemberGroupLogic.subtitle(owner: "Kai", agents: agents, members: []) == "Kai, you, coder, video")
}

@Test func herNameIsTheMemberMarkedYouOnlyWhenItIsHersAlone() {
    #expect(MemberGroupLogic.myName(members: facts.members) == "Jasmine")
    #expect(MemberGroupLogic.myName(members: nil) == nil)
    let twins = [HostContract.MyRoomMember(name: "Jasmine", owner: false, you: true), HostContract.MyRoomMember(name: "Jasmine", owner: false, you: false)]
    #expect(MemberGroupLogic.myName(members: twins) == nil)
}

@Test func herProposalIsHersAcrossLaunchesByHerName() {
    var data = EntryData()
    data.notice = "roomCardWaiting"
    data.kind = RoomInviteLogic.toolKind
    data.proposer = "Jasmine"
    data.invitee = "Ben"
    data.state = "waiting"
    data.waitingOn = "owner"
    let p = Entry(id: "n2", seq: 3, botId: "demo", rev: 1, kind: "notice", turn: 3, data: data, createdAt: 3, updatedAt: 3)
    #expect(RoomInviteLogic.note(for: p, owner: "Kai", mine: [], me: "Jasmine")?.lead == "You asked Kai to let Ben in")
    #expect(RoomInviteLogic.note(for: p, owner: "Kai", mine: [], me: nil)?.lead == "Jasmine asked Kai to let Ben in")
    #expect(RoomInviteLogic.note(for: p, owner: "Kai", mine: [], me: "Sam")?.lead == "Jasmine asked Kai to let Ben in")
}

// MARK: addedBy

@Test func onlyAnAgentSheAddedCanBeTakenBackAndItSaysSo() {
    #expect(agents.map(\.addedByMe) == [false, true])
    let rows = MemberGroupLogic.sharedRows(granted: granted, agents: agents, added: [], working: [])
    #expect(rows.map(\.trailing) == [.remove, .add])
    #expect(rows[0].line == "Can work \u{00B7} added by you")
    #expect(rows[1].line == "Can work")
    // The owner's agents never say who added them, and have no button.
    #expect(MemberGroupLogic.ownerRows(owner: "Kai", agents: agents).allSatisfy { $0.trailing == .nothing && !$0.line.contains("added") })
}

@Test func aHostWithoutAddedByStillTakesBackWhatThisLaunchAdded() {
    let old = HostContract.MyRoom(id: "demo", name: "x", agents: ["video"], ownerName: "Kai", stay: 1)
    let a = MemberGroupLogic.agents(room: old, granted: granted)
    #expect(MemberGroupLogic.sharedRows(granted: granted, agents: a, added: [], working: []).map(\.trailing) == [.inGroup, .add])
    #expect(MemberGroupLogic.sharedRows(granted: granted, agents: a, added: ["video"], working: []).map(\.trailing) == [.remove, .add])
}

// MARK: the owner's side

@Test func theOwnerReadsAQuestionOnAPersonAsHerDecisionAndAHoldAsWaitingOnHim() {
    let asked = MemberGroupLogic.ownerNote(for: pointer(agent: "video", on: "jasmine", reason: "ask"), person: "Jasmine")
    #expect(asked?.lead == "video asked Jasmine \u{00B7} Jasmine decides")
    #expect(asked?.waiting == "waiting on Jasmine")
    #expect(MemberGroupLogic.ownerNote(for: pointer(agent: "video", on: "jasmine", reason: "ask"), person: nil) == nil)
    let hold = MemberGroupLogic.ownerNote(for: pointer(reason: "hold"), person: nil)
    #expect(hold?.kind == .hold)
    #expect(hold?.waiting == "waiting on you")
    // His own asks keep their card.
    #expect(MemberGroupLogic.ownerNote(for: pointer(reason: "ask"), person: nil) == nil)
    #expect(MemberGroupLogic.ownerNote(for: pointer(), person: nil) == nil)
}

@Test func theOwnersClosedPointersSayHowTheyEnded() {
    #expect(MemberGroupLogic.ownerNote(for: pointer(agent: "video", on: "jasmine", state: "closed", reason: "ask", outcome: "allowed"), person: "Jasmine")?.lead == "video \u{00B7} Jasmine answered")
    #expect(MemberGroupLogic.ownerNote(for: pointer(state: "closed", reason: "hold", outcome: "declined"), person: nil)?.lead == "coder \u{00B7} you said not now")
    #expect(MemberGroupLogic.ownerNote(for: pointer(state: "closed", reason: "hold", outcome: "allowed"), person: nil)?.lead == "coder \u{00B7} you said yes, it answers here")
}

@Test func theOwnersHeaderListsThePeopleThenHimAsYouThenTheAgents() {
    #expect(RoomPeopleLogic.ownerSubtitle(people: ["Jasmine"], agents: "coder, video") == "Jasmine, you, coder, video")
    #expect(RoomPeopleLogic.ownerSubtitle(people: ["Jasmine", "Ben"], agents: "") == "Jasmine, Ben, you")
}

// MARK: lastLineId

@Test func aWorkTopicCarriesTheNewestLineItIsShown() throws {
    let json = Data(#"{"id":"t1","title":"Cut","line":"x","open":{"kind":"room","id":"demo"},"updatedAt":1,"agents":["video"],"lastLineId":"e42"}"#.utf8)
    #expect(try JSONDecoder().decode(HostContract.MemberWorkTopic.self, from: json).lastLineId == "e42")
    let old = Data(#"{"id":"t1","title":"Cut","line":"x","open":{"kind":"chat","id":"c"},"updatedAt":1,"agents":[]}"#.utf8)
    #expect(try JSONDecoder().decode(HostContract.MemberWorkTopic.self, from: old).lastLineId == nil)
}
