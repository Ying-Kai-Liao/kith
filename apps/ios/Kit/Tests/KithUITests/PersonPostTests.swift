import Foundation
import Testing
@testable import KithKit
@testable import KithUI

// Another person's message in a group room: who it is from, and that nothing of it is dropped.

private func entry(_ n: Int64 = 1, _ text: String = "@designer", sender: String? = nil, nonce: String? = nil,
                   prompter: EntryPrompter? = nil, status: String? = nil, thread: String? = nil, kind: String = "user") -> Entry {
    var data = EntryData(text: text)
    data.sender = sender.map { try! JSONDecoder().decode(EntrySender.self, from: Data($0.utf8)) }
    data.clientNonce = nonce
    data.prompter = prompter
    data.status = status
    data.final = kind == "agent" ? true : nil
    return Entry(id: "e\(n)", seq: n, botId: "room", threadId: thread, rev: n, kind: kind, turn: n, data: data,
                 createdAt: n * 1000, updatedAt: n * 1000)
}

private let robin = #"{"person":"guest-1a2b3c","name":"Robin Park"}"#
private let sam = #"{"person":"guest-9f8e7d","name":"Sam Lee"}"#
private let asked = EntryPrompter(kind: "person", name: "guest-1a2b3c")

private func who(_ e: Entry, invitee: Bool = false, known: String? = nil) -> PostingPerson? {
    e.postingPerson(invitee: invitee, owner: "Kai", known: { _ in known })
}

@Test func aPersonsPostIsCalledByTheNameItCarries() {
    #expect(who(entry(sender: robin, prompter: asked)) == PostingPerson(id: "guest-1a2b3c", name: "Robin Park"))
    #expect(who(entry(sender: #"{"person":"guest-1","name":"  Robin  "}"#))?.name == "Robin")
}

@Test func aMissingNameOrTheIdAsNameFallsBackAndNeverShowsTheId() {
    for sender in [#"{"person":"guest-1"}"#, #"{"person":"guest-1","name":" "}"#, #"{"person":"guest-1","name":"guest-1"}"#] {
        #expect(who(entry(sender: sender), known: "Robin")?.name == "Robin")
        #expect(who(entry(sender: sender))?.name == "A guest")
        #expect(who(entry(sender: sender), known: "guest-1")?.name == "A guest")
    }
}

@Test func theNameLookedUpBeatsTheOneOnAnOldLine() {
    let old = #"{"person":"k3y","name":"Old typed name"}"#
    #expect(who(entry(sender: old), known: "Robin Park")?.name == "Robin Park")
    #expect(who(entry(sender: old))?.name == "Old typed name")
}

@Test func ownWordsPromptsAndBotsAreNotAPersonsPost() {
    #expect(who(entry(prompter: EntryPrompter(kind: "app"))) == nil)
    // An agent asked from a person chat: no sender, so it keeps its prompt line.
    #expect(who(entry(prompter: asked)) == nil)
    #expect(who(entry(prompter: EntryPrompter(kind: "schedule", name: "daily"))) == nil)
    #expect(who(entry(sender: #"{"botId":"bg1","name":"Grok"}"#)) == nil)
    #expect(who(entry(sender: robin, kind: "agent")) == nil)
}

@Test func anInvitedPersonSeesTheOwnerAndOthersButNotThemselves() {
    #expect(who(entry(), invitee: true) == PostingPerson(id: "owner", name: "Kai"))
    #expect(who(entry(sender: robin), invitee: true)?.name == "Robin Park")
    // The host gives the nonce to the sender alone.
    #expect(who(entry(sender: sam, nonce: "n1"), invitee: true) == nil)
    // The owner is given every nonce.
    #expect(who(entry(sender: robin, nonce: "n1"))?.name == "Robin Park")
}

@Test func onePersonsRunShowsTheirNameOnceAndTwoNeverShareOne() {
    let list = [entry(1, sender: robin), entry(2, sender: robin), entry(3, sender: sam),
                // The invited person's view: the owner's (no sender), then her own confirmed and pending ones.
                entry(4), entry(5), entry(6, sender: #"{"person":"jasmine"}"#, nonce: "a"), entry(7, nonce: "b"), entry(8)]
    let starts = ThreadFeed.replies(list, invitee: true).compactMap { if case let .entry(_, start) = $0 { start } else { nil } }
    #expect(starts == [true, false, true, true, false, true, false, true])
    let chat = ChatItem.build(list, invitee: true).compactMap { if case let .entry(_, start) = $0.kind { start } else { nil } }
    #expect(chat == starts)
}

@Test func theOwnersAppAndTerminalMessagesStayOneRun() {
    let starts = ThreadFeed.replies([entry(1, nonce: "a"), entry(2), entry(3, nonce: "b")])
        .compactMap { if case let .entry(_, start) = $0 { start } else { nil } }
    #expect(starts == [true, false, false])
}

@Test func theNameIsShownAgainAfterAnUnsentLine() {
    let starts = ThreadFeed.replies([entry(1, "", sender: robin, status: "unsent"), entry(2, sender: robin)])
        .compactMap { if case let .entry(_, start) = $0 { start } else { nil } }
    #expect(starts == [true, true])
}

@Test func aTopicRoomKeepsTheWholeMessageWithItsAttachments() {
    var photo = entry(1, "", sender: robin, prompter: asked)
    photo.data.attachments = [Attachment(id: "a1", name: "photo-1.jpg", size: 367_588)]
    let second = entry(2, "and this", sender: robin, prompter: asked)
    let reply = entry(3, "Got it.", thread: "e1", kind: "agent")
    let rows = RoomFlow.rows([photo, second, reply])
    let messages = rows.compactMap { if case let .user(e) = $0 { e } else { nil } }
    #expect(messages.map(\.id) == ["e1", "e2"])
    #expect(messages[0].data.attachments?.map(\.name) == ["photo-1.jpg"])
    #expect(!rows.contains { if case .prompt = $0 { true } else { false } })
    #expect(rows.compactMap { if case let .agent(run) = $0 { run.to } else { nil } } == ["Robin Park"])
    #expect(RoomFlow.groupStart(messages[0], after: rows.first))
    #expect(!RoomFlow.groupStart(messages[1], after: .user(messages[0])))
    #expect(RoomFlow.groupStart(entry(4, sender: sam), after: .user(messages[1])))
}

@Test func aPersonAskWithNoSenderNeverShowsAnId() {
    let rows = RoomFlow.rows([entry(1, "hi", prompter: asked), entry(2, "Yes.", thread: "e1", kind: "agent")],
                             names: RoomNames(prompters: PromptNames(resolve: { _ in nil })))
    #expect(rows.contains { if case .prompt(_, "A guest", _, _) = $0 { true } else { false } })
    #expect(rows.compactMap { if case let .agent(run) = $0 { run.to } else { nil } }.isEmpty)
}

@MainActor @Test func aMemberLooksASenderUpByKeyInTheRoomsMembers() {
    let suite = "PersonPostTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "test"),
                         storage: SharedStore.Context(accountID: UUID().uuidString, suite: suite)) { FakeRemote(.connecting) }
    defer { store.retire() }
    let robinNow = HostContract.MyRoomMember(name: "Robin Park", owner: false, you: false, key: "k3y")
    store.myRooms["room"] = HostContract.MyRoom(id: "room", name: "Spring menu", agents: [], stay: 1, members: [robinNow])
    #expect(store.postingPerson(of: entry(sender: #"{"person":"k3y","name":"guest-1a2b3c"}"#))?.name == "Robin Park")
    #expect(store.personName("k3y") == "Robin Park")
    #expect(store.personName("guest-9f8e7d") == "A guest")
}

@Test func topicLatestSaysTheSpeakersName() {
    #expect(TopicLatest.name(entry(sender: robin, prompter: asked), prompters: PromptNames(), speaker: "Robin Park") == "Robin Park")
}

@MainActor @Test func aQuoteNamesThePersonOrTheBotThatWroteIt() {
    let suite = "PersonPostTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "test"),
                         storage: SharedStore.Context(accountID: UUID().uuidString, suite: suite)) { FakeRemote(.connecting) }
    defer { store.retire() }
    #expect(store.replyName(of: entry(sender: robin, prompter: asked)) == "Robin Park")
    #expect(store.replyName(of: entry(sender: #"{"botId":"bg1","name":"Grok"}"#)) == "Grok")
    #expect(store.replyName(of: entry(nonce: "n1")) == "You")
}

@MainActor @Test func aLookupThatKnowsNoNameDoesNotHideTheLinesName() {
    let suite = "PersonPostTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "test"),
                         storage: SharedStore.Context(accountID: UUID().uuidString, suite: suite)) { FakeRemote(.connecting) }
    defer { store.retire() }
    store.roomPeopleList = [HostPerson(personId: "guest-1a2b3c", name: PersonName.nobody)]
    #expect(store.knownPersonName("guest-1a2b3c") == nil)
    #expect(store.postingPerson(of: entry(sender: robin))?.name == "Robin Park")
    #expect(store.personName("guest-1a2b3c") == "A guest")
}
