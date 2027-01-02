import Foundation
import Testing
@testable import KithKit

// An invited person's group (designer pp_pages.py jasmine(): S['jv:demo'], K['jvadd']): who is whose, the notes the room's
// pointers become, her own question, the box's default @tag and the + sheet's rows.

private let room = HostContract.MyRoom(
    id: "demo", name: "5 Dec demo", agents: ["coder", "video"],
    agentList: [HostContract.MyRoomAgent(id: "b-coder", name: "coder"), HostContract.MyRoomAgent(id: "b-video", name: "video")],
    ownerName: "Kai", stay: 1)
private let granted = [GrantedAgent(agent: "designer", name: "designer", role: .member), GrantedAgent(agent: "video", name: "video", role: .member),
                       GrantedAgent(agent: "whos-kai", name: "whos-kai", role: .guest)]
private var agents: [GroupAgent] { MemberGroupLogic.agents(room: room, granted: granted) }

/// Her own line carries her `clientNonce` (the host gives it to the sender alone); the owner's does not.
private func user(_ id: String, _ text: String, seq: Int64, hers: Bool = true) -> Entry {
    var data = EntryData(text: text, clientNonce: hers ? "nonce-\(id)" : nil)
    return Entry(id: id, seq: seq, botId: "demo", rev: 1, kind: "user", turn: seq, data: data, createdAt: seq, updatedAt: seq)
}

private func agentReply(_ id: String, by author: String, seq: Int64) -> Entry {
    var data = EntryData(text: "ok")
    data.author = author
    return Entry(id: id, seq: seq, botId: "demo", rev: 1, kind: "agent", turn: seq, data: data, createdAt: seq, updatedAt: seq)
}

private func pointer(_ id: String = "n1", agent: String, seq: Int64, waitingOn: String? = "owner", state: String = "waiting", owner: String? = "Kai",
                     card: String? = nil, ask: RoomAsk? = nil) -> Entry {
    var data = EntryData()
    data.notice = "roomCardWaiting"
    data.agent = agent
    data.waitingOn = waitingOn
    data.state = state
    data.ownerName = owner
    data.card = card
    data.ask = ask
    return Entry(id: id, seq: seq, botId: "demo", rev: 1, kind: "notice", turn: seq, data: data, createdAt: seq, updatedAt: seq)
}

@Test func roomAgentsAreMarkedByHerGrants() {
    #expect(agents.map(\.name) == ["coder", "video"])
    #expect(agents.map(\.isMine) == [false, true])
    #expect(agents[1].agent == "video")
    #expect(agents[1].role == .member)
}

@Test func theHeaderListsTheOwnerHerAndTheAgents() {
    #expect(MemberGroupLogic.subtitle(owner: "Kai", agents: agents) == "Kai, coder, video")
}

@Test func theTopNoteSaysWhoseAgentsAreHere() {
    #expect(MemberGroupLogic.topNote(owner: "Kai", agents: agents, startedFromChat: true)
            == "Kai started this from your chat · coder is Kai's, video is shared with you")
    // No origin known: that part is left out, not guessed.
    #expect(MemberGroupLogic.topNote(owner: "Kai", agents: agents, startedFromChat: false) == "coder is Kai's, video is shared with you")
    #expect(MemberGroupLogic.topNote(owner: "Kai", agents: [], startedFromChat: true) == nil)
}

@Test func herAtOfAnAgentSheWasNotGivenIsAHoldNote() {
    let entries = [user("m1", "@coder can the PDF carry our logo on the cover?", seq: 1)]
    let note = MemberGroupLogic.note(for: pointer(agent: "coder", seq: 2), entries: entries, agents: agents, owner: "Kai")
    #expect(note?.kind == .hold)
    #expect(note?.lead == "coder isn't shared with you, so Kai is asked once before it answers you here")
    #expect(note?.waiting == "waiting on Kai")
}

@Test func theOwnersOwnAskIsNotAHold() {
    // Nothing of hers @'d coder (Kai's own line did): Kai's own run asked Kai.
    let entries = [user("m1", "@video cut it to 30 s", seq: 1), user("m2", "@coder deploy it", seq: 2, hers: false)]
    let note = MemberGroupLogic.note(for: pointer(agent: "coder", seq: 3), entries: entries, agents: agents, owner: "Kai")
    #expect(note?.kind == .ownerAsk)
    #expect(note?.lead == "coder asked Kai")
    #expect(note?.waiting == "waiting on Kai")
}

@Test func anAgentSheWasGivenIsNeverAHold() {
    let entries = [user("m1", "@video cut it to 30 s", seq: 1)]
    #expect(MemberGroupLogic.note(for: pointer(agent: "video", seq: 2), entries: entries, agents: agents, owner: "Kai")?.kind == .ownerAsk)
}

@Test func anOldPointerWithoutWaitingOnMeansTheOwnerAndTheNameFallsBack() {
    let entries = [user("m1", "@coder hi", seq: 1)]
    let old = pointer(agent: "coder", seq: 2, waitingOn: nil, owner: nil)
    let note = MemberGroupLogic.note(for: old, entries: entries, agents: agents, owner: MemberRoomLogic.ownerLabel)
    #expect(note?.kind == .hold)
    #expect(note?.waiting == "waiting on the owner")
}

@Test func theHostsOwnerNameWinsOverTheRoomsAndAClosedPointerReadsAsAnswered() {
    let note = MemberGroupLogic.note(for: pointer(agent: "coder", seq: 2, state: "closed", owner: "Kai"), entries: [], agents: agents, owner: "Someone")
    #expect(note?.kind == .answered)
    #expect(note?.lead == "coder · Kai answered")
    #expect(note?.waiting == nil)
}

@Test func herOwnAskIsAQuestionNotANote() {
    let ask = RoomAsk(title: "Subtitles in Chinese only, or Chinese and English?",
                      options: [PermissionOption(optionId: "o1", name: "中文", kind: "allow_once"), PermissionOption(optionId: "o2", name: "中文 + English", kind: "allow_once")])
    let p = pointer(agent: "video", seq: 3, waitingOn: "person-jasmine", card: "card-1", ask: ask)
    #expect(MemberGroupLogic.note(for: p, entries: [], agents: agents, owner: "Kai") == nil)
    let entry = MemberGroupLogic.ask(from: p)
    #expect(entry?.id == "card-1")
    #expect(entry?.data.toolName == "AskUserQuestion")
    #expect(entry?.data.canAnswer == true)
    #expect(entry?.data.options?.map(\.optionId) == ["o1", "o2"])
}

@Test func aQuestionSheCannotAnswerHasNoCardAndNoButtons() {
    let ask = RoomAsk(title: "Which?", options: [PermissionOption(optionId: "o1", name: "A", kind: "allow_once"), PermissionOption(optionId: "o2", name: "B", kind: "allow_once")])
    // Waits on another person: the host sends her no card.
    #expect(MemberGroupLogic.ask(from: pointer(agent: "video", seq: 3, waitingOn: "someone-else")) == nil)
    // The owner's: no card either.
    #expect(MemberGroupLogic.ask(from: pointer(agent: "video", seq: 3, waitingOn: "owner", card: "c", ask: ask)) == nil)
    // Closed, or with fewer than two answers.
    #expect(MemberGroupLogic.ask(from: pointer(agent: "video", seq: 3, waitingOn: "p", state: "closed", card: "c", ask: ask)) == nil)
    #expect(MemberGroupLogic.ask(from: pointer(agent: "video", seq: 3, waitingOn: "p", card: "c", ask: RoomAsk(title: "?", options: [ask.options![0]]))) == nil)
    // Waits on someone else with no card of hers: a note.
    #expect(MemberGroupLogic.note(for: pointer(agent: "video", seq: 3, waitingOn: "someone-else"), entries: [], agents: agents, owner: "Kai")?.kind == .someoneElse)
}

@Test func theBoxTagIsTheAgentThatSpokeLastAndAnAtOfHerOwnWins() {
    let entries = [agentReply("a1", by: "b-video", seq: 1), agentReply("a2", by: "b-coder", seq: 2), agentReply("a3", by: "b-video", seq: 3)]
    let tag = MemberGroupLogic.defaultTag(entries: entries, agents: agents)
    #expect(tag?.name == "video")
    #expect(MemberGroupLogic.tagged("cut it shorter", tag: tag, agents: agents) == "@video cut it shorter")
    #expect(MemberGroupLogic.tagged("@coder add the logo", tag: tag, agents: agents) == "@coder add the logo")
    #expect(MemberGroupLogic.tagged("hello", tag: nil, agents: agents) == "hello")
    // Chinese runs straight on into an @; the host wakes coder for it, so video isn't asked too.
    #expect(MemberGroupLogic.tagged("請@coder 加上標誌", tag: tag, agents: agents) == "請@coder 加上標誌")
    #expect(MemberGroupLogic.defaultTag(entries: [], agents: agents) == nil)
}

@Test func thePlusSheetRowsFollowHerGrantsAndTheRoom() {
    let rows = MemberGroupLogic.sharedRows(granted: granted, agents: agents, added: [], working: [])
    #expect(rows.map(\.name) == ["designer", "video", "whos-kai"])
    #expect(rows.map(\.line) == ["Can work", "Can work", "Can ask"])
    #expect(rows.map(\.trailing) == [.add, .inGroup, .add])
    // One she added here can be taken back; one being added has no button.
    let later = MemberGroupLogic.sharedRows(granted: granted, agents: agents, added: ["video"], working: ["designer"])
    #expect(later.map(\.trailing) == [.working, .remove, .add])
}

@Test func theOwnersAgentsHereHaveNoButton() {
    let rows = MemberGroupLogic.ownerRows(owner: "Kai", agents: agents)
    #expect(rows.map(\.name) == ["coder"])
    #expect(rows.first?.line == "Kai's · in this group, asks Kai before answering you")
    #expect(rows.first?.trailing == .nothing)
    #expect(MemberGroupLogic.addFooter(owner: "Kai") == "Only agents Kai shared with you. To bring in another of Kai's agents, ask Kai in the chat.")
}

@Test func theLimitLineNeedsOneKnownLimitAcrossHerAgentsHere() {
    let video = HostContract.MyUsageAgent(agent: "video", name: "video", spentCents: 0, limitCents: 2000)
    #expect(MemberGroupLogic.limitLine([video], agents: agents) == "$20 a month")
    #expect(MemberGroupLogic.limitLine([HostContract.MyUsageAgent(agent: "video", name: "video")], agents: agents) == nil)
    #expect(MemberGroupLogic.limitLine([HostContract.MyUsageAgent(agent: "video", name: "video", limitCents: 2000, limitUnknown: true)], agents: agents) == nil)
    #expect(MemberGroupLogic.limitLine([], agents: agents) == nil)
}

@Test func aHostWithNoGrantsMarksNothingAsHers() {
    let none = MemberGroupLogic.agents(room: room, granted: nil)
    #expect(none.allSatisfy { !$0.isMine })
}

@Test func aNoteNamesTheAgentByItsDisplayNameNotTheIdTheHostSends() {
    let shown = HostContract.MyRoom(
        id: "demo", name: "5 Dec demo", agents: ["coder", "video"],
        agentList: [HostContract.MyRoomAgent(id: "b-coder", name: "Coder"), HostContract.MyRoomAgent(id: "b-video", name: "Video")],
        ownerName: "Kai", stay: 1)
    let list = MemberGroupLogic.agents(room: shown, granted: nil)
    #expect(MemberGroupLogic.note(for: pointer(agent: "coder", seq: 2), entries: [], agents: list, owner: "Kai")?.lead == "Coder asked Kai")
    #expect(MemberGroupLogic.note(for: pointer(agent: "video", seq: 3, state: "closed"), entries: [], agents: list, owner: "Kai")?.lead.hasPrefix("Video") == true)
    // An agent the room does not list keeps the host's own word.
    #expect(MemberGroupLogic.note(for: pointer(agent: "ghost", seq: 4), entries: [], agents: list, owner: "Kai")?.lead == "ghost asked Kai")
    #expect(MemberGroupLogic.subtitle(owner: "Kai", agents: list) == "Kai, Coder, Video")
    // The owner's side resolves the same way when the app knows the bot.
    #expect(MemberGroupLogic.ownerNote(for: pointer(agent: "remy", seq: 5, waitingOn: "jasmine"), person: "Jasmine", agentName: "Remy")?.lead == "Remy asked Jasmine")
}
