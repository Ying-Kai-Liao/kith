import Foundation
import Testing
@testable import KithKit

// "Invite someone" in an invited person's group (designer pp_pages.py K['jvadd'], kith:designer 12-04): her row, her note in the
// room, Kai's card, and what his answer does. The invite link is a password: only the share decision ever holds it.

private let room = HostContract.MyRoom(
    id: "demo", name: "5 Dec demo", agents: ["coder", "video"],
    agentList: [HostContract.MyRoomAgent(id: "b-coder", name: "coder"), HostContract.MyRoomAgent(id: "b-video", name: "video")],
    ownerName: "Kai", stay: 1)

private func agentsFor(_ granted: [GrantedAgent]) -> [GroupAgent] { MemberGroupLogic.agents(room: room, granted: granted) }

private func pointer(invitee: String, state: String = "waiting", proposer: String = "Jasmine", kind: String? = "roomInvite") -> Entry {
    var data = EntryData()
    data.notice = "roomCardWaiting"
    data.agent = invitee
    data.waitingOn = "owner"
    data.state = state
    data.ownerName = "Kai"
    data.kind = kind
    data.proposer = proposer
    data.invitee = invitee
    return Entry(id: "p1", seq: 4, botId: "demo", rev: 1, kind: "notice", turn: 4, data: data, createdAt: 4, updatedAt: 4)
}

private func card(status: String = "pending", selected: String? = nil, known: String? = nil, outcome: String? = nil) -> Entry {
    var data = EntryData(status: status)
    data.toolKind = "roomInvite"
    data.personName = "Jasmine"
    data.title = "Jasmine asks to let in Ben"
    data.detail = "Ben (new person) joins 5 Dec demo · can use video here, up to $10 a month, and nowhere else."
    data.roomInvite = RoomInviteCard(room: "demo", name: "Ben", contact: "ben@x.io", known: known, agents: ["video"])
    data.options = [PermissionOption(optionId: "allow", name: "Let them in", kind: "roomInvite"),
                    PermissionOption(optionId: "notnow", name: "Not now", kind: "roomInvite")]
    data.selected = selected
    data.outcome = outcome
    return Entry(id: "c1", seq: 3, botId: "demo", rev: 1, kind: "permission", turn: 3, data: data, createdAt: 3, updatedAt: 3)
}

private func answer(_ json: String) throws -> RoomInviteAnswer {
    try JSONDecoder().decode(RoomInviteAnswer.self, from: Data(json.utf8))
}

// MARK: her + sheet

@Test func theRowIsOfferedOnlyToSomeoneHoldingARoomAgent() {
    let withVideo = agentsFor([GrantedAgent(agent: "video", name: "video", role: .member)])
    #expect(RoomInviteLogic.canInvite(agents: withVideo))
    // Only Kai's agents here, none given to her (the host refuses her then): no row.
    let none = agentsFor([GrantedAgent(agent: "designer", name: "designer", role: .member)])
    #expect(!RoomInviteLogic.canInvite(agents: none))
    #expect(!RoomInviteLogic.canInvite(agents: []))
    #expect(RoomInviteLogic.rowSubtitle(owner: "Kai") == "Kai lets them in")
}

@Test func sendNeedsAName() {
    #expect(!RoomInviteLogic.canSend(name: ""))
    #expect(!RoomInviteLogic.canSend(name: "  \n"))
    #expect(RoomInviteLogic.canSend(name: " Ben "))
    #expect(RoomInviteLogic.footer(owner: "Kai", name: "") == "Kai decides. If Kai says yes, Kai sends them the invite.")
    #expect(RoomInviteLogic.footer(owner: "Kai", name: " Ben ") == "Kai decides. If Kai says yes, Kai sends Ben the invite.")
}

@Test func anOldHostReadsAsNeedingAnUpdateAndTheHostsOwnWordsStay() {
    struct Refused: LocalizedError { var errorDescription: String? { "You have too many invitations waiting for the owner; wait for an answer." } }
    struct Unknown: LocalizedError { var errorDescription: String? { "unknown method: proposeRoomInvite" } }
    #expect(RoomInviteLogic.refusal(Unknown(), owner: "Kai") == "Kai's computer needs an update before you can invite someone.")
    #expect(RoomInviteLogic.refusal(Refused(), owner: "Kai") == "You have too many invitations waiting for the owner; wait for an answer.")
}

// MARK: the pointer

@Test func herOwnAskReadsYouAskedAndOthersReadHerName() {
    let mine = RoomInviteLogic.note(for: pointer(invitee: "Ben"), owner: "Kai", mine: ["ben"])
    #expect(mine?.lead == "You asked Kai to let Ben in")
    #expect(mine?.waiting == "waiting on Kai")
    #expect(mine?.kind == .invite)
    let others = RoomInviteLogic.note(for: pointer(invitee: "Ben"), owner: "Kai", mine: [])
    #expect(others?.lead == "Jasmine asked Kai to let Ben in")
}

@Test func aClosedInvitePointerSaysKaiAnsweredWithNothingWaiting() {
    let closed = pointer(invitee: "Ben", state: "closed")
    let note = RoomInviteLogic.note(for: closed, owner: "Kai", mine: ["ben"])
    #expect(note?.lead == "Kai answered your invite for Ben")
    #expect(note?.waiting == nil)
    #expect(RoomInviteLogic.note(for: closed, owner: "Kai", mine: [])?.lead == "Kai answered Jasmine's invite for Ben")
}

@Test func theOwnersPointerWaitsOnHim() {
    #expect(RoomInviteLogic.ownerNote(for: pointer(invitee: "Ben"))?.lead == "Jasmine wants to invite Ben")
    #expect(RoomInviteLogic.ownerNote(for: pointer(invitee: "Ben"))?.waiting == "waiting on you")
    #expect(RoomInviteLogic.ownerNote(for: pointer(invitee: "Ben", state: "closed"))?.waiting == nil)
    // A room hold's pointer (no kind) keeps its own reading.
    #expect(RoomInviteLogic.ownerNote(for: pointer(invitee: "video", kind: nil)) == nil)
}

@Test func theHostsOutcomeLineReplacesTheClosedPointersNote() {
    var line = EntryData(text: "Kai let Ben in.")
    line.author = ""
    line.unanswered = true
    let outcome = Entry(id: "o1", seq: 5, botId: "demo", rev: 1, kind: "agent", turn: 5, data: line, createdAt: 5, updatedAt: 5)
    #expect(RoomInviteLogic.isOutcomeLine(outcome))
    #expect(RoomInviteLogic.note(for: pointer(invitee: "Ben", state: "closed"), owner: "Kai", mine: ["ben"], entries: [outcome]) == nil)
    // A line about someone else leaves the note; an agent's own "didn't answer" is not an outcome line.
    #expect(RoomInviteLogic.note(for: pointer(invitee: "Mia", state: "closed"), owner: "Kai", mine: [], entries: [outcome]) != nil)
    var own = line
    own.author = "b-video"
    #expect(!RoomInviteLogic.isOutcomeLine(Entry(id: "o2", seq: 6, botId: "demo", rev: 1, kind: "agent", turn: 6, data: own, createdAt: 6, updatedAt: 6)))
}

@Test func anOlderPointerWithNoKindKeepsTheHoldAndAskReading() {
    let old = pointer(invitee: "video", kind: nil)
    #expect(RoomInviteLogic.note(for: old, owner: "Kai", mine: []) == nil)
    let agents = agentsFor([GrantedAgent(agent: "video", name: "video", role: .member)])
    #expect(MemberGroupLogic.note(for: old, entries: [], agents: agents, owner: "Kai")?.lead == "video asked Kai")
    // An invite pointer is the invite note's, never an agent's hold or ask.
    #expect(MemberGroupLogic.note(for: pointer(invitee: "Ben"), entries: [], agents: agents, owner: "Kai") == nil)
}

// MARK: Kai's card

@Test func theCardReadsInTheDesignersWords() {
    let c = card()
    #expect(RoomInviteLogic.isCard(c))
    #expect(RoomInviteLogic.title(c) == "Jasmine asks you to let Ben in")
    #expect(RoomInviteLogic.detail(c).hasPrefix("Ben (new person) joins 5 Dec demo"))
    // Her contact sits on a second line when the card's text does not carry it.
    #expect(RoomInviteLogic.detail(c).hasSuffix("ben@x.io (from Jasmine)"))
    let titles = (c.data.options ?? []).map { RoomInviteLogic.buttonTitle($0, name: "Ben") }
    #expect(titles == ["Let Ben in", "Not now"])
    // An ordinary room hold keeps its own wording.
    var hold = card()
    hold.data.roomInvite = nil
    #expect(!RoomInviteLogic.isCard(hold))
}

@Test func anAnsweredOrClosedCardGivesWayToOneLine() {
    #expect(RoomInviteLogic.resultLine(card()) == nil)
    #expect(RoomInviteLogic.resultLine(card(status: "answered", selected: "allow")) == "You let Ben in")
    #expect(RoomInviteLogic.resultLine(card(status: "answered", selected: "allow", known: "p-ben")) == "Ben is in the room")
    #expect(RoomInviteLogic.resultLine(card(status: "answered", selected: "notnow")) == "Not now \u{00B7} Ben")
    #expect(RoomInviteLogic.resultLine(card(status: "cancelled", outcome: "They left the room.")) == "They left the room.")
    #expect(RoomInviteLogic.resultLine(card(status: "cancelled")) == "Closed \u{00B7} Ben")
}

@Test func theCardRidesTheCodecWithoutAnyLink() throws {
    let json = """
    {"id":"c1","seq":3,"botId":"demo","rev":1,"kind":"permission","turn":3,"createdAt":3,"updatedAt":3,
     "data":{"status":"pending","toolKind":"roomInvite","personName":"Jasmine",
             "roomInvite":{"room":"demo","name":"Ben","contact":null,"known":null,"agents":["video"],"gen":3}}}
    """
    let entry = try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
    #expect(entry.data.roomInvite?.name == "Ben")
    #expect(entry.data.roomInvite?.agents == ["video"])
    #expect(RoomInviteLogic.isCard(entry))
}

// MARK: his answer

@Test func letThemInWithALinkOpensTheShareSheet() throws {
    let reply = try answer("""
    {"inviteId":"inv1","link":"https://kith.example/i/secret","appLink":"kith://i/secret","kithLink":"x","expiresAt":1700000000000,
     "personId":"p-ben","name":"Ben","contact":"ben@x.io"}
    """)
    guard case let .share(invite, name) = RoomInviteLogic.outcome(of: reply, name: "Ben") else { Issue.record("expected a share"); return }
    #expect(invite.link == "https://kith.example/i/secret")
    #expect(invite.inviteId == "inv1")
    #expect(invite.personId == "p-ben")
    #expect(name == "Ben")
}

@Test func aKnownPersonIsSeatedWithNoShareSheet() throws {
    let reply = try answer(#"{"seated":true,"personId":"p-ben","name":"Ben"}"#)
    #expect(RoomInviteLogic.outcome(of: reply, name: "Ben") == .seated(name: "Ben"))
}

@Test func aSecondAnswerShowsAsAnsweredWithNoSecondShareSheet() throws {
    #expect(RoomInviteLogic.outcome(of: try answer(#"{"closed":true}"#), name: "Ben") == .alreadyAnswered)
}

@Test func notNowAndAnEmptyAnswerShareNothing() throws {
    #expect(RoomInviteLogic.outcome(of: try answer("{}"), name: "Ben") == .done)
    // A reply without an invite id can't be shared, whatever else it holds.
    #expect(RoomInviteLogic.outcome(of: try answer(#"{"link":"https://kith.example/i/x"}"#), name: "Ben") == .done)
}

@Test func theOwnersNoteStepsAsideWhileHisCardWaitsAndOutcomeLinesLoseTheirStop() {
    let waiting = card()
    #expect(RoomInviteLogic.ownerNote(for: pointer(invitee: "Ben"), entries: [waiting]) == nil)
    #expect(RoomInviteLogic.ownerNote(for: pointer(invitee: "Ben"), entries: [])?.waiting == "waiting on you")
    #expect(RoomInviteLogic.ownerNote(for: pointer(invitee: "Ben"), entries: [card(status: "answered", selected: "allow")])?.waiting == "waiting on you")
    #expect(RoomInviteLogic.ownerNote(for: pointer(invitee: "Ben", state: "closed"), entries: [waiting])?.lead == "You answered \u{00B7} invite for Ben")
    var line = EntryData()
    line.text = "Kai let Mia in."
    let entry = Entry(id: "o1", seq: 5, botId: "demo", rev: 1, kind: "agent", turn: 5, data: line, createdAt: 5, updatedAt: 5)
    #expect(RoomInviteLogic.outcomeText(entry) == "Kai let Mia in")
}
