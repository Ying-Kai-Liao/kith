import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func entry(_ seq: Int64, _ kind: String, _ text: String = "", prompter: EntryPrompter? = nil, status: String? = nil,
                   author: String? = nil) -> Entry {
    var data = EntryData(text: text, status: status)
    data.final = kind == "agent" ? true : nil
    data.prompter = prompter
    data.author = author
    return Entry(id: "e\(seq)", seq: seq, botId: "helper", rev: seq, kind: kind, turn: 1, data: data,
                 createdAt: seq * 1000, updatedAt: seq * 1000)
}

private func exchange(_ seq: Int64, peer: String = "dex") -> Entry {
    var data = EntryData(text: "Messaged \(peer): hi", status: "completed")
    data.heading = "Messaged \(peer): hi"
    data.delegationId = "d\(seq)"
    data.sourceBotId = "helper"
    data.targetBotId = peer
    data.botMessage = BotMessage(sourceBotId: "helper", targetBotId: peer, text: "hi", reply: "ok", detail: nil)
    return Entry(id: "x\(seq)", seq: seq, botId: "helper", rev: seq, kind: "notice", turn: 1, data: data,
                 createdAt: seq * 1000, updatedAt: seq * 1000)
}

private let sam = EntryPrompter(kind: "person", name: "sam")
private let manager = EntryPrompter(kind: "manager")
private let own = EntryPrompter(kind: "app")

private func flow(_ entries: [Entry], working: Bool = false) -> [ChatItem] {
    OthersRun.fold(ChatItem.build(entries, groupingExchanges: true), working: working, botId: "helper")
}

private func runs(_ items: [ChatItem]) -> [OthersRunGroup] {
    items.compactMap { if case let .othersRun(group) = $0.kind { group } else { nil } }
}

// MARK: the main flow

@Test func theMainFlowKeepsOnlyKaiAndTheAgentRepliesToKai() {
    let items = flow([entry(1, "user", "hi", prompter: own), entry(2, "agent", "hello"),
                      entry(3, "user", "digest", prompter: EntryPrompter(kind: "schedule", name: "daily")), entry(4, "agent", "done"),
                      entry(5, "user", "back", prompter: own), entry(6, "agent", "yes")])
    let shown = items.compactMap { item -> String? in if case let .entry(e, _) = item.kind { e.id } else { nil } }
    #expect(shown == ["e1", "e2", "e5", "e6"])
    #expect(runs(items).count == 1)
}

@Test func botExchangesJoinTheRunInsteadOfShowingALine() {
    let items = flow([entry(1, "user", "hi", prompter: own), exchange(2), exchange(3), entry(4, "agent", "back to you")])
    #expect(items.contains { if case .exchanges = $0.kind { true } else { false } } == false)
    let group = runs(items).first
    #expect(group?.line.who == ["dex"])
    #expect(group?.line.replies == 2)
    // A reply to Kai after the exchanges is in the main flow, outside the run.
    #expect(items.contains { if case let .entry(e, _) = $0.kind { e.id == "e4" } else { false } })
}

@Test func anAnswerToKaiAfterOthersPromptedIsOutsideTheRun() {
    let items = flow([entry(1, "user", "a", prompter: sam), entry(2, "agent", "r"),
                      entry(3, "user", "mine", prompter: own), entry(4, "agent", "r2")])
    #expect(runs(items).first?.items.map(\.id) == ["e1", "e2"])
}

@Test func aTaskCardEndsARunAndIsNeverSwallowed() {
    var root = entry(3, "user", "task", prompter: own)
    root.data.task = true
    let items = flow([entry(1, "user", "a", prompter: sam), entry(2, "agent", "r"), root, entry(4, "agent", "t1")])
    #expect(runs(items).count == 1)
    #expect(items.contains { if case .task = $0.kind { true } else { false } })
}

// MARK: the line

@Test func theLineNamesAtMostTwoThenCountsTheRest() {
    var line = RunLine(who: ["Dex", "Ana", "Bo", "Cy"], replies: 3, topics: ["Trip", "Budget", "Pets"], live: false, botId: "x")
    #expect(line.headline == "Worked with Dex, Ana +2")
    #expect(line.detail == " · 3 replies · Trip, Budget +1")
    line.live = true
    #expect(line.headline == "Working with Dex, Ana +2")
    #expect(RunLine(who: ["Dex"], replies: 1).detail == " · 1 reply")
    #expect(RunLine(who: ["Dex"]).detail == "")
    #expect(RunLine().headline == "Worked with others")
}

@Test func theLineFollowsTheLastReplyingBot() {
    let items = flow([entry(1, "user", "a", prompter: sam), entry(2, "agent", "r", author: "helper"),
                      entry(3, "agent", "r2", author: "dex")])
    #expect(runs(items).first?.line.botId == "dex")
}

@Test func topicTitlesOfTheRunReachTheLine() {
    var topical = entry(2, "agent", "r")
    topical.data.topic = EntryTopic(id: "t", title: "Trip planning", untilAt: 0)
    let group = runs(OthersRun.fold(flowItemsWithoutTopics([entry(1, "user", "a", prompter: sam), topical]), working: false)).first
    #expect(group?.line.topics == ["Trip planning"])
}

private func flowItemsWithoutTopics(_ entries: [Entry]) -> [ChatItem] {
    ChatItem.build(entries, groupingExchanges: true, foldingTopics: false)
}

// MARK: wake-ups, own messages

@Test func wakeUpsAreHiddenEntirely() {
    let items = ChatItem.build([entry(1, "user", "hi", prompter: own), entry(2, "user", "[kith wake run-1] CI passed", prompter: manager),
                                entry(3, "agent", "ok")], groupingExchanges: true)
    let ids = items.compactMap { item -> String? in if case let .entry(e, _) = item.kind { e.id } else { nil } }
    #expect(ids == ["e1", "e3"])
    #expect(WakeUp.isWake(entry(9, "user", "[kith wake x] y")))
    #expect(!WakeUp.isWake(entry(9, "agent", "[kith wake x] y")))
    #expect(!WakeUp.isWake(entry(9, "user", "wake me later")))
}

@Test func wakeNoticesAreHiddenAndOtherInfoNoticesAreNot() {
    func notice(_ text: String) -> Entry { entry(9, "notice", text) }
    #expect(WakeUp.isWake(notice("Sam allowed cargo test once; go on.")))
    #expect(WakeUp.isWake(notice("3 things happened while this session was idle:\n1. CI passed")))
    #expect(WakeUp.isWake(notice("A key is ready. Use it through kith-auth exec; never print it.")))
    #expect(WakeUp.isWake(notice("[kith wake run-2] CI passed")))
    for kept in ["Stopped.", "The agent hit its output limit.", "The agent hit its step limit for this turn.",
                 "Spend limit reached; running anyway.", "Couldn't switch to the call model.",
                 "Stopping to start again with your correction."] {
        #expect(!WakeUp.isWake(notice(kept)))
    }
}

@Test func ownMessagesFoldAboveFourLines() {
    #expect(OwnGist.folded("one\ntwo\nthree\nfour") == nil)
    let long = "First sentence of it.\nsecond\nthird\nfourth\nfifth"
    #expect(OwnGist.folded(long)?.lines == 5)
    #expect(OwnGist.folded(long)?.gist == "First sentence of it.")
    #expect(OwnGist.moreTitle(lines: 5) == "more · 5 lines")
}

@Test func aLongUnbrokenParagraphCountsAsTheLinesItWraps() {
    #expect(OwnGist.lines(String(repeating: "word ", count: 60)) > OwnGist.maxLines)
    #expect(OwnGist.lines("short") == 1)
}

@Test func theGistIsTheFirstSentenceOfTwelveOrElseTheFirst140() {
    #expect(OwnGist.gist(of: "Hi. This is longer than twelve chars. More.") == "Hi. This is longer than twelve chars.")
    let flat = String(repeating: "abcdefghi ", count: 30)
    let gist = OwnGist.gist(of: flat)
    #expect(gist.hasSuffix("…") && gist.count == OwnGist.cut + 1)
    #expect(OwnGist.gist(of: "no\n\nend   mark") == "no end mark")
}

@Test func terminalMessagesCarryTheTag() {
    #expect(OwnGist.isTerminal(entry(1, "user", "x", prompter: EntryPrompter(kind: "terminal"))))
    #expect(!OwnGist.isTerminal(entry(1, "user", "x", prompter: own)))
}

// MARK: answered asks

private func ask(_ status: String, selected: String? = nil, title: String = "npm test", card: String? = nil) -> Entry {
    var e = entry(1, "permission", "", status: status)
    e.data.title = title
    e.data.options = [PermissionOption(optionId: "yes", name: "Allow once", kind: "allow_once"),
                      PermissionOption(optionId: "no", name: "Deny", kind: "reject_once")]
    e.data.selected = selected
    e.data.card = card
    return e
}

@Test func anAnsweredAskIsOneLineWithTheAnswerFirst() {
    #expect(AskPill.of(ask("answered", selected: "yes"))?.text == "Allow once · npm test")
    #expect(AskPill.of(ask("answered", selected: "no"))?.ok == false)
}

@Test func aRememberedAllowKeepsItsLeadWholeAndLetsTheToolGiveWay() {
    var e = ask("answered", selected: "yes", title: "")
    e.data.outcome = "Allowed, and remembered for personal: mcp__hermes-tools__skill_view"
    let pill = AskPill.of(e)
    #expect(pill?.answer == "Allowed, and remembered for personal")
    #expect(pill?.question == "mcp__hermes-tools__skill_view")
}

@Test func nobodyAnsweringReadsNoAnswerMuted() {
    let pill = AskPill.of(ask("expired"))
    #expect(pill?.text == "No answer · npm test")
    #expect(pill?.muted == true)
    #expect(AskPill.of(ask("cancelled"))?.muted == true)
}

@Test func aPendingAskKeepsItsCard() {
    #expect(AskPill.of(ask("pending")) == nil)
}

@Test func aDecisionCardsQuestionSaysSo() {
    #expect(AskPill.of(ask("answered", selected: "yes", title: "Ship it?", card: "decision"))?.text == "Allow once · Decision: Ship it?")
}

// MARK: topic dividers

@Test func aDividerPrecedesATopicAndCarriesTheDateOnlyWithoutADaySeparator() {
    var root = entry(2, "user", "plan", prompter: own)
    root.data.topic = EntryTopic(id: "t", title: "Trip", untilAt: 3000)
    let built = ChatItem.build([entry(1, "agent", "before"), root, entry(3, "agent", "in topic")], groupingExchanges: true)
    let divided = TopicDivider.insert(into: built)
    let kinds = divided.map { item -> String in
        switch item.kind {
        case .separator: "sep"
        case .entry: "entry"
        case .topic: "topic"
        case let .subject(_, dated): dated ? "subject+date" : "subject"
        default: "other"
        }
    }
    #expect(kinds == ["sep", "entry", "subject+date", "topic"])
}

@Test func aDividerOmitsTheDateRightBelowASeparator() {
    var root = entry(2, "user", "plan", prompter: own)
    root.data.topic = EntryTopic(id: "t", title: "Trip", untilAt: 3000)
    // More than an hour after the first message: the topic gets a time separator above it.
    root.createdAt = 7_300_000
    root.updatedAt = 7_300_000
    let divided = TopicDivider.insert(into: ChatItem.build([entry(1, "agent", "before"), root], groupingExchanges: true))
    guard let at = divided.firstIndex(where: { if case .subject = $0.kind { true } else { false } }),
          case let .subject(_, dated) = divided[at].kind else { Issue.record("no divider"); return }
    #expect(!dated)
    if case .separator = divided[at - 1].kind {} else { Issue.record("no separator above") }
}

@Test func foldLinesGetNoDivider() {
    let divided = TopicDivider.insert(into: flow([entry(1, "user", "a", prompter: sam), entry(2, "agent", "r")]))
    #expect(!divided.contains { if case .subject = $0.kind { true } else { false } })
}

// MARK: levels and pinch

@Test func theLevelDecidesWhichFoldsAreOpen() {
    // Gist (folded): a fold is open only by its own choice. Full: open unless closed by its own choice.
    #expect(FoldLevel.isOpen(gistMode: true, own: nil) == false)
    #expect(FoldLevel.isOpen(gistMode: true, own: true) == true)
    #expect(FoldLevel.isOpen(gistMode: false, own: nil) == true)
    #expect(FoldLevel.isOpen(gistMode: false, own: false) == false)
    #expect(FoldLevel.isOpen(gistMode: true, own: false, focused: true) == true)
}

@Test func aPinchPastItsThresholdFoldsOrOpensAndAtALimitBounces() {
    #expect(GistSetting.pinch(scale: 0.6, current: false) == .fold)
    #expect(GistSetting.pinch(scale: 0.6, current: true) == .atFoldLimit)
    #expect(GistSetting.pinch(scale: 1.5, current: true) == .open)
    #expect(GistSetting.pinch(scale: 1.5, current: false) == .atOpenLimit)
    #expect(GistSetting.pinch(scale: 0.9, current: true) == .none)
    #expect(GistSetting.limitNote(.atOpenLimit) == "Everything is open")
    #expect(GistSetting.limitNote(.atFoldLimit) == "Long replies are already folded")
    #expect(GistSetting.limitNote(.fold) == nil)
}

@Test func theLiveScaleStaysSlight() {
    #expect(FoldMotion.liveScale(1) == 1)
    #expect(FoldMotion.liveScale(0.1) == 0.92)
    #expect(FoldMotion.liveScale(5) == 1.08)
    #expect(FoldMotion.liveScale(1.1) > 1 && FoldMotion.liveScale(1.1) < 1.08)
}
