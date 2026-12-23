import Foundation
import Testing
@testable import KithKit

private func entry(_ n: Int64, _ kind: String = "agent", bot: String = "coder", author: String? = nil, thread: String? = nil,
                   task: Bool? = nil, topic: String? = "t", final: Bool? = nil) -> Entry {
    var data = EntryData(text: "m\(n)")
    data.final = final ?? (kind == "agent" ? true : nil)
    data.author = author
    data.task = task
    return Entry(id: "e\(n)", seq: n, botId: bot, threadId: thread, rev: n, kind: kind, turn: n, data: data, createdAt: n * 1000, updatedAt: n * 1000,
                 topicId: topic)
}

// MARK: the message box

@Test func theBoxIsTaggedWithWhoSpokeLastInTheRoom() {
    let entries = [entry(1, author: "coder"), entry(2, author: "architect"), entry(3, "user")]
    #expect(RoomSend.defaultTag(entries: entries, topicAgents: ["coder", "architect"]) == "architect")
}

@Test func aRoomOfOneShotAsksIsTaggedWithTheAgentThatWasAsked() {
    // Only Kai's (or a manager's) line: nobody replied yet, so the topic's agent is the tag. Never an empty box.
    #expect(RoomSend.defaultTag(entries: [entry(1, "user", thread: nil)], topicAgents: ["designer"]) == "designer")
    #expect(RoomSend.defaultTag(entries: [entry(1, "user", bot: "video")], topicAgents: []) == "video")
}

@Test func anAgentWithoutAnAuthorIsTheChatsOwn() {
    #expect(RoomSend.defaultTag(entries: [entry(1, bot: "coder")], topicAgents: []) == "coder")
}

@Test func aSendCarriesAThreadTheRoomShows() {
    let entries = [entry(1, "user", task: true), entry(2, thread: "e1"), entry(3, "user", bot: "architect", thread: "e9")]
    #expect(RoomSend.root(in: entries) == HostContract.SendFrom(botId: "architect", rootId: "e9"))
    // A room whose lines are all in the main lane: a task root stands for its thread.
    #expect(RoomSend.root(in: [entry(1, "user", task: true)]) == HostContract.SendFrom(botId: "coder", rootId: "e1"))
    #expect(RoomSend.root(in: []) == nil)
}

@Test func anOptimisticLocalEchoIsNeverTheThreadASendComesFrom() {
    var local = entry(5, "user", thread: "x")
    local.id = "local-abc"
    #expect(RoomSend.root(in: [entry(1, thread: "e0"), local])?.rootId == "e0")
}

@Test func typingAtListsTheRoomsAgentsFirstThenTheRestNoneTwice() {
    let list = RoomSend.choices(inRoom: ["coder", "architect"], all: ["architect", "designer", "coder", "video"])
    #expect(list.map(\.id) == ["coder", "architect", "designer", "video"])
    #expect(list.map(\.inTopic) == [true, true, false, false])
}

@Test func theFirstPickSwapsTheTagAndALaterPickAddsAnother() {
    var state = RoomSend.pick("designer", tags: ["coder"], swapped: false)
    #expect(state.tags == ["designer"] && state.swapped)
    state = RoomSend.pick("coder", tags: state.tags, swapped: state.swapped)
    #expect(state.tags == ["designer", "coder"])
    // Picking a tagged agent again takes it off, but the last one stays.
    state = RoomSend.pick("designer", tags: state.tags, swapped: true)
    #expect(state.tags == ["coder"])
    #expect(RoomSend.pick("coder", tags: ["coder"], swapped: true).tags == ["coder"])
}

@Test func twoTagsMakeTwoSendsFromTheSameThread() {
    let from = HostContract.SendFrom(botId: "coder", rootId: "e1")
    let plans = RoomSend.plans(text: "  ship it  ", tags: ["coder", "architect", "coder"], from: from)
    #expect(plans == [RoomSend.Plan(botId: "coder", text: "ship it", from: from), RoomSend.Plan(botId: "architect", text: "ship it", from: from)])
}

@Test func nothingToSendWithoutTextATagOrAThread() {
    let from = HostContract.SendFrom(botId: "coder", rootId: "e1")
    #expect(RoomSend.plans(text: "  ", tags: ["coder"], from: from).isEmpty)
    #expect(RoomSend.plans(text: "hi", tags: [], from: from).isEmpty)
    #expect(RoomSend.plans(text: "hi", tags: ["coder"], from: nil).isEmpty)
}

@Test func theSendBodyCarriesFromAsBotIdAndRootId() throws {
    let params = HostContract.SendParams(botId: "coder", text: "hi", from: HostContract.SendFrom(botId: "architect", rootId: "e9"))
    let json = try JSONSerialization.jsonObject(with: JSONEncoder().encode(params)) as? [String: Any]
    let from = json?["from"] as? [String: String]
    #expect(from == ["botId": "architect", "rootId": "e9"])
    #expect(json?["botId"] as? String == "coder")
}

// MARK: the room's entries

private final class FakeTopicHost: TopicHost, @unchecked Sendable {
    var all: [Entry]
    var calls: [(before: Int64?, limit: Int)] = []
    init(_ all: [Entry]) { self.all = all }
    func topicEntries(topicId: String, before: Int64?, limit: Int) async throws -> [Entry] {
        calls.append((before, limit))
        return Array(all.filter { $0.seq < (before ?? .max) }.sorted { $0.seq < $1.seq }.suffix(limit))
    }
}

@MainActor @Test func theRoomOpensOnTheNewestPageAndPagesEarlier() async {
    let host = FakeTopicHost((1...(Int64(RoomStore.pageSize) + 10)).map { entry($0) })
    let room = RoomStore(topicId: "t", host: { host })
    await room.load()
    #expect(room.phase == .ready)
    #expect(room.entries.count == RoomStore.pageSize)
    #expect(room.entries.last?.seq == Int64(RoomStore.pageSize) + 10)
    #expect(room.hasEarlier)
    await room.loadEarlier()
    #expect(room.entries.count == RoomStore.pageSize + 10)
    #expect(!room.hasEarlier)
    #expect(host.calls.last?.before == 11)
}

@MainActor @Test func aShortTopicHasNoEarlierPage() async {
    let room = RoomStore(topicId: "t", host: { FakeTopicHost([entry(1), entry(2)]) })
    await room.load()
    #expect(!room.hasEarlier)
    await room.loadEarlier()
    #expect(room.entries.count == 2)
}

@MainActor @Test func aReloadAddsWhatIsNewAndKeepsWhatIsHeld() async {
    let host = FakeTopicHost([entry(1), entry(2)])
    let room = RoomStore(topicId: "t", host: { host })
    await room.load()
    host.all.append(entry(3))
    await room.load()
    #expect(room.entries.map(\.id) == ["e1", "e2", "e3"])
}

@MainActor @Test func aLiveEntryMergesByIdAndTheNewerRevisionWins() async {
    let room = RoomStore(topicId: "t", host: { FakeTopicHost([entry(1)]) })
    await room.load()
    var newer = entry(1)
    newer.rev = 9
    newer.data.text = "edited"
    room.merge([newer, entry(2)])
    #expect(room.entries.map(\.id) == ["e1", "e2"])
    #expect(room.entries.first?.data.text == "edited")
    var older = entry(1)
    older.rev = 1
    room.merge([older])
    #expect(room.entries.first?.data.text == "edited")
}

@MainActor @Test func aRoomWithNoConnectionFailsPlainlyAndKeepsWhatItHas() async {
    let room = RoomStore(topicId: "t", host: { nil })
    await room.load()
    #expect(room.phase == .failed("Not connected to your computer."))
}

// MARK: Work

@Test func aWorkTopicReadsTheHostsLastLine() throws {
    let json = #"{"id":"w","kind":"thread","title":"Tide","agents":["otto"],"lastLine":"Shipped the table.","updatedAt":5}"#
    let topic = try JSONDecoder().decode(WorkTopic.self, from: Data(json.utf8))
    #expect(topic.lastLine == "Shipped the table.")
    let old = try JSONDecoder().decode(WorkTopic.self, from: Data(#"{"id":"w","title":"Tide"}"#.utf8))
    #expect(old.lastLine == "")
}

@Test func theLiveLineNamesWhoWorksOnATopicNow() {
    func bot(_ id: String, lanes: [WorkingLane]) -> Bot {
        var b = try! JSONDecoder().decode(Bot.self, from: Data(#"{"id":"\#(id)","name":"\#(id.capitalized)","status":"working"}"#.utf8))
        b.workingLanes = lanes
        return b
    }
    let bots = [bot("otto", lanes: [WorkingLane(chat: "otto", thread: "r1")]), bot("mira", lanes: [WorkingLane(chat: "mira", thread: nil)]),
                bot("juno", lanes: [WorkingLane(chat: "juno", thread: "r2")])]
    let live = WorkLive.topics(bots: bots, root: { chat, thread in
        thread == "r1" ? entry(1, bot: chat, topic: "w1") : nil
    })
    // mira works in a main lane (no thread) and juno's root is unknown: neither names a topic.
    #expect(live == ["w1": ["otto"]])
    #expect(WorkLive.line(["Otto"]) == "Otto is working")
    #expect(WorkLive.line(["Otto", "Mira"]) == "Otto and Mira are working")
    #expect(WorkLive.line(["Otto", "Mira", "Juno"]) == "Otto, Mira and Juno are working")
}

@Test func entriesDecodeTopicAndAside() throws {
    let json = #"{"id":"e","seq":1,"botId":"b","rev":1,"kind":"agent","turn":1,"data":{},"createdAt":1,"updatedAt":1,"topicId":"t9","aside":true}"#
    let e = try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
    #expect(e.topicId == "t9" && e.aside == true)
    let old = try JSONDecoder().decode(Entry.self, from: Data(#"{"id":"e","seq":1,"botId":"b","rev":1,"kind":"agent","turn":1,"data":{},"createdAt":1,"updatedAt":1}"#.utf8))
    #expect(old.topicId == nil && old.aside == nil)
}

@Test func chatStyleAndSteeringStayWithTheirDraft() {
    #expect(ChatIntent.ask.compose("/review") == "/review")
    #expect(ChatIntent.plan.compose("fix it").contains("Do not execute"))
    #expect(ChatIntent.team.compose("ship it").contains("approval"))
    var root = entry(1, "user", task: true)
    root.data.status = "sent"
    var waiting = entry(2, "user", thread: "e1")
    waiting.data.status = "queued"
    #expect(ChatIntent.target([root, waiting], thread: "e1") == "e1")
    #expect(ChatIntent.target([root, waiting], thread: nil) == nil)
}

@Test func aRoomDraftPinsItsAudienceAndRetriesOnlyMissingReplies() throws {
    var draft = RoomDraft()
    draft.edit("Review it", defaultTag: "coder")
    #expect(draft.recipients(defaultTag: "designer") == ["coder"])
    draft.pick("designer", defaultTag: "coder")
    #expect(draft.tags == ["designer"])
    draft.pick("coder", defaultTag: "designer")
    #expect(draft.tags == ["designer", "coder"])
    draft.begin()
    let nonce = draft.nonces["designer"]
    #expect(nonce != nil)
    draft.delivered("coder")
    draft = try JSONDecoder().decode(RoomDraft.self, from: JSONEncoder().encode(draft))
    draft.begin()
    #expect(draft.tags == ["designer"])
    #expect(draft.nonces["designer"] == nonce)
    draft.edit("Revised", defaultTag: "coder")
    #expect(draft.nonces.isEmpty)
    draft.delivered("designer")
    #expect(draft.text.isEmpty)
    #expect(draft.recipients(defaultTag: "coder") == ["coder"])
}
