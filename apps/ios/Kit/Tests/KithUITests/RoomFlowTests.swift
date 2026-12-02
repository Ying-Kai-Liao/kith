import Foundation
import Testing
@testable import KithKit
@testable import KithUI

// A topic's room (designer 12-01): nothing folded, agent talk reads as a conversation.

private let minute: Int64 = 60_000
private let t0: Int64 = 1_700_000_000_000

private func entry(_ n: Int64, _ kind: String, _ text: String = "", author: String? = nil, thread: String? = nil,
                   prompter: EntryPrompter? = nil, at minutes: Int64? = nil, bot: String = "coder") -> Entry {
    var data = EntryData(text: text)
    data.final = kind == "agent" ? true : nil
    data.author = author
    data.prompter = prompter
    let at = t0 + (minutes ?? n) * minute
    return Entry(id: "e\(n)", seq: n, botId: bot, threadId: thread, rev: n, kind: kind, turn: n, data: data, createdAt: at, updatedAt: at, topicId: "t")
}

private let manager = EntryPrompter(kind: "manager")
private let kai = EntryPrompter(kind: "app")
private var names: RoomNames { RoomNames(agent: { ["coder": "coder", "architect": "architect"][$0] ?? $0 }) }

private func runs(_ rows: [RoomRow]) -> [RoomAgentRun] {
    rows.compactMap { if case let .agent(run) = $0 { run } else { nil } }
}

@Test func aManagersBriefIsAPromptLineWithItsFullText() {
    let brief = "Add a budget field.\nKeep the share sheet as it is.\nTests please."
    let rows = RoomFlow.rows([entry(1, "user", brief, prompter: manager), entry(2, "agent", "On it.", author: "coder", thread: "e1")], names: names)
    guard case let .prompt(_, who, text, _)? = rows.first(where: { if case .prompt = $0 { true } else { false } }) else { Issue.record("no prompt"); return }
    #expect(who == "a flow manager")
    #expect(text == brief)
}

@Test func kaisOwnWordsAreHisBubbleNotAPromptLine() {
    let rows = RoomFlow.rows([entry(1, "user", "ship tonight", prompter: kai)], names: names)
    #expect(rows.contains { if case .user = $0 { true } else { false } })
    #expect(!rows.contains { if case .prompt = $0 { true } else { false } })
}

@Test func consecutiveRepliesOfOneAgentShareOneFaceWithTheTimeOnTheFirst() {
    let rows = RoomFlow.rows([entry(1, "user", "go", prompter: manager), entry(2, "agent", "one", author: "coder", thread: "e1", at: 2),
                              entry(3, "agent", "two", author: "coder", thread: "e1", at: 3),
                              entry(4, "agent", "review", author: "architect", thread: "e1", at: 4),
                              entry(5, "agent", "three", author: "coder", thread: "e1", at: 5)], names: names)
    let r = runs(rows)
    #expect(r.map(\.agent) == ["coder", "architect", "coder"])
    #expect(r[0].lines.map(\.id) == ["e2", "e3"])
    #expect(r[0].time == Date(milliseconds: t0 + 2 * minute))
}

@Test func anAgentsReplyToAnAgentsPromptNamesWhoItAnswers() {
    let asked = EntryPrompter(kind: "agent", name: "architect")
    let rows = RoomFlow.rows([entry(1, "user", "is 0.85 safe?", prompter: asked), entry(2, "agent", "Yes.", author: "coder", thread: "e1")], names: names)
    #expect(runs(rows).first?.to == "architect")
}

@Test func aReplyToKaiNamesNoOne() {
    let rows = RoomFlow.rows([entry(1, "user", "hi", prompter: kai), entry(2, "agent", "hello", author: "coder", thread: "e1")], names: names)
    #expect(runs(rows).first?.to == nil)
}

@Test func aReplyToAManagerNamesTheManager() {
    let rows = RoomFlow.rows([entry(1, "user", "go", prompter: manager), entry(2, "agent", "done", author: "coder", thread: "e1")], names: names)
    #expect(runs(rows).first?.to == "manager")
}

@Test func theTeamToolTalkReadsAsTwoMessagesBetweenTheAgents() {
    var talk = entry(1, "notice", "Messaged architect")
    talk.data.botMessage = BotMessage(sourceBotId: "coder", targetBotId: "architect", text: "Cutoff?", reply: "108.")
    let r = runs(RoomFlow.rows([talk], names: names))
    #expect(r.map(\.agent) == ["coder", "architect"])
    #expect(r.map(\.to) == ["architect", "coder"])
    #expect(r.map { $0.lines[0].text } == ["Cutoff?", "108."])
}

@Test func aLongReplyCarriesAShortSummaryAndItsLineCount() {
    let long = "The cache key was the problem.\n- one\n- two\n- three\n- four\nDone."
    let line = runs(RoomFlow.rows([entry(1, "agent", long, author: "coder")], names: names)).first?.lines.first
    #expect(line?.summary == "The cache key was the problem.")
    #expect(line?.lines == 6)
    #expect(OwnGist.moreTitle(lines: 6) == "more · 6 lines")
    let short = runs(RoomFlow.rows([entry(1, "agent", "Short.", author: "coder")], names: names)).first?.lines.first
    #expect(short?.summary == nil)
}

@Test func aDayDividerOpensEachDay() {
    var cal = Calendar(identifier: .gregorian)
    cal.timeZone = TimeZone(identifier: "UTC")!
    let rows = RoomFlow.rows([entry(1, "agent", "a", author: "coder", at: 0), entry(2, "agent", "b", author: "coder", at: 60 * 24 + 5)],
                             names: names, calendar: cal)
    let days = rows.compactMap { if case let .day(d) = $0 { d } else { nil } }
    #expect(days.count == 2)
    // The two days make two runs: a face and name do not carry across midnight.
    #expect(runs(rows).count == 2)
}

@Test func aQuestionForKaiIsACardInOrder() {
    var ask = entry(2, "permission")
    ask.data.status = "pending"
    ask.data.title = "Ship tonight?"
    let rows = RoomFlow.rows([entry(1, "agent", "Ready.", author: "coder"), ask], names: names)
    #expect(rows.last?.holds(entry: "e2") == true)
}

@Test func wakeUpsAndStepsNeverShow() {
    let rows = RoomFlow.rows([entry(1, "user", "[kith wake run-1] CI passed", prompter: manager), entry(2, "tool"), entry(3, "thought", "hm"),
                              entry(4, "agent", "ok", author: "coder")], names: names)
    #expect(rows.count == 2)
    #expect(runs(rows).count == 1)
}

@Test func theSameEntryHeardTwiceShowsOnce() {
    let e = entry(1, "agent", "once", author: "coder")
    #expect(runs(RoomFlow.rows([e, e], names: names)).first?.lines.count == 1)
}

@Test func rowsFollowTimeNotArrivalOrder() {
    let rows = RoomFlow.rows([entry(3, "agent", "later", author: "architect", at: 9), entry(2, "agent", "first", author: "coder", at: 2)], names: names)
    #expect(runs(rows).map(\.agent) == ["coder", "architect"])
}

@Test func aRoutinesPromptIsNamedByItsJobAndItsRunAnswersNoOne() {
    let schedule = EntryPrompter(kind: "schedule", name: "Nightly archive")
    let rows = RoomFlow.rows([entry(1, "user", "Archive the notes.", prompter: schedule),
                              entry(2, "agent", "Done.", author: "coder", thread: "e1")], names: names)
    guard case let .prompt(_, who, _, _)? = rows.first(where: { if case .prompt = $0 { true } else { false } }) else { Issue.record("no prompt"); return }
    #expect(who == "Nightly archive")
    #expect(runs(rows).first?.to == nil)
}
