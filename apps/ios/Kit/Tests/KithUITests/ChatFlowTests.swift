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

private func aside(_ e: Entry) -> Entry {
    var e = e
    e.aside = true
    return e
}

private func topical(_ e: Entry, _ topic: String) -> Entry {
    var e = e
    e.topicId = topic
    return e
}

private func shownIds(_ entries: [Entry], visible: Bool = true) -> [String] {
    ChatItem.build(visible ? MainChat.visible(entries) : entries, groupingExchanges: true).compactMap { item -> String? in
        if case let .entry(e, _) = item.kind { e.id } else { nil }
    }
}

// MARK: the main flow

@Test func theMainChatKeepsOnlyKaiTheAgentsRepliesAndItsTellingLines() {
    let ids = shownIds([entry(1, "user", "hi", prompter: own), entry(2, "agent", "hello"), entry(5, "user", "back", prompter: own),
                        entry(6, "agent", "yes"), entry(7, "agent", "Nightly archive is done.")])
    #expect(ids == ["e1", "e2", "e5", "e6", "e7"])
}

@Test func whatTheHostFilesAsideNeverShowsInTheMainChat() {
    let entries = [entry(1, "user", "hi", prompter: own), aside(entry(2, "user", "brief", prompter: manager)),
                   aside(entry(3, "agent", "working on it")), entry(4, "agent", "hello")]
    #expect(shownIds(entries) == ["e1", "e4"])
    // The store's own readers leave aside rows out too, so a live event for one never flashes into the chat.
    #expect(MainChat.visible(entries).map(\.id) == ["e1", "e4"])
}

@Test func anEntryFromAnOlderHostWithoutAsideCountsAsNotAside() {
    var plain = entry(1, "agent", "hello")
    plain.aside = nil
    #expect(MainChat.visible([plain]).count == 1)
    var no = plain
    no.aside = false
    #expect(MainChat.visible([no]).count == 1)
}

@Test func theClientFiltersOnAsideAloneNotOnWhoPrompted() {
    // The host's backfill marked the old rows; the client keeps no second rule of its own.
    let entries = [entry(1, "user", "hi", prompter: own), entry(2, "user", "review it", prompter: sam),
                   entry(3, "user", "from the terminal", prompter: EntryPrompter(kind: "terminal"))]
    #expect(MainChat.visible(entries).map(\.id) == ["e1", "e2", "e3"])
}

@Test func theFirstMessageAfterADividerShowsItsFaceAgain() {
    let entries = [topical(entry(1, "agent", "a"), "a"), topical(entry(2, "agent", "same agent, same topic"), "a"),
                   topical(entry(3, "agent", "next topic"), "b")]
    let divided = TopicDivider.insert(into: ChatItem.build(entries, groupingExchanges: true), titles: { $0 })
    let starts = divided.compactMap { item -> Bool? in if case let .entry(_, start) = item.kind { start } else { nil } }
    #expect(starts == [true, false, true])
}

@Test func botExchangesNoLongerFoldIntoAWorkedWithLine() {
    let items = ChatItem.build([entry(1, "user", "hi", prompter: own), exchange(2), entry(4, "agent", "back to you")], groupingExchanges: true)
    #expect(items.contains { if case .exchanges = $0.kind { true } else { false } })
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

@Test func aRememberedAllowReadsAlwaysAllowedForTheAgentWithTheShortToolName() {
    var e = ask("answered", selected: "yes", title: "")
    e.data.outcome = "Allowed, and remembered for personal: mcp__hermes-tools__skill_view"
    let pill = AskPill.of(e)
    #expect(pill?.answer == "Always allowed for personal")
    #expect(pill?.question == "skill_view")
    #expect(pill?.text == "Always allowed for personal · skill_view")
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

@Test func aDividerCarriesNoDateAndNeedsNoSeparatorOfItsOwnOnTheSameDay() {
    var root = entry(2, "user", "plan", prompter: own)
    root.data.topic = EntryTopic(id: "t", title: "Trip", untilAt: 3000)
    let built = ChatItem.build([entry(1, "agent", "before"), root, entry(3, "agent", "in topic")], groupingExchanges: true)
    let divided = TopicDivider.insert(into: built)
    let kinds = divided.map { item -> String in
        switch item.kind {
        case .separator: "sep"
        case .entry: "entry"
        case .topic: "topic"
        case .subject: "subject"
        default: "other"
        }
    }
    #expect(kinds == ["sep", "entry", "subject", "topic"])
}

private func at(_ e: Entry, _ date: Date) -> Entry {
    var e = e
    e.createdAt = Int64(date.timeIntervalSince1970 * 1000)
    e.updatedAt = e.createdAt
    return e
}

private func flow(_ items: [ChatItem]) -> [String] {
    items.map { item in
        switch item.kind {
        case .separator: "sep"
        case let .entry(e, _): e.id
        case .topicDivider: "divider"
        default: "other"
        }
    }
}

@Test func aTopicChangeOnTheSameDayIsADividerWithoutASeparator() {
    let noon = Calendar.current.date(bySettingHour: 12, minute: 0, second: 0, of: Date(timeIntervalSince1970: 86_400 * 300))!
    let entries = [at(topical(entry(1, "agent", "a"), "a"), noon), at(topical(entry(2, "agent", "b"), "b"), noon.addingTimeInterval(600))]
    let divided = TopicDivider.insert(into: ChatItem.build(entries, groupingExchanges: true), titles: { $0 })
    #expect(flow(divided) == ["sep", "divider", "e1", "divider", "e2"])
}

@Test func aTopicChangeAcrossADayGetsASeparatorThenTheDivider() {
    // Twenty minutes apart, across midnight: the chat's own hour rule adds no separator, the day change does.
    let late = Calendar.current.date(bySettingHour: 23, minute: 50, second: 0, of: Date(timeIntervalSince1970: 86_400 * 300))!
    let entries = [at(topical(entry(1, "agent", "a"), "a"), late), at(topical(entry(2, "agent", "b"), "b"), late.addingTimeInterval(1200))]
    let divided = TopicDivider.insert(into: ChatItem.build(entries, groupingExchanges: true), titles: { $0 })
    #expect(flow(divided) == ["sep", "divider", "e1", "sep", "divider", "e2"])
}

@Test func anAgentToAgentExchangeTheHostFilesAsideNeverShowsInTheMainChat() {
    let items = ChatItem.build(MainChat.visible([entry(1, "user", "hi", prompter: own), aside(exchange(2))]), groupingExchanges: true)
    #expect(!items.contains { if case .exchanges = $0.kind { true } else { false } })
}

private func dividers(_ items: [ChatItem]) -> [String] {
    items.compactMap { if case let .topicDivider(topic, title) = $0.kind { "\(topic):\(title)" } else { nil } }
}

@Test func aDividerStandsWhereTheFlowGoesIntoAnotherHostTopic() {
    let titles = ["a": "Nightly archive", "b": "Tide table"]
    let entries = [topical(entry(1, "agent", "Archive is done."), "a"), topical(entry(2, "agent", "More."), "a"),
                   topical(entry(3, "user", "now the tide table", prompter: own), "b"), topical(entry(4, "agent", "Done."), "b"),
                   topical(entry(5, "agent", "Archive again."), "a")]
    let divided = TopicDivider.insert(into: ChatItem.build(entries, groupingExchanges: true), titles: { titles[$0] })
    #expect(dividers(divided) == ["a:Nightly archive", "b:Tide table", "a:Nightly archive"])
    // Each divider sits right before the entry that opens its topic.
    let order = divided.map { item -> String in
        switch item.kind {
        case let .entry(e, _): e.id
        case .topicDivider: "divider"
        default: "other"
        }
    }
    #expect(order.filter { $0 != "other" } == ["divider", "e1", "e2", "divider", "e3", "e4", "divider", "e5"])
}

@Test func smallTalkWithoutAListedTopicGetsNoDivider() {
    let entries = [topical(entry(1, "agent", "ok"), "small"), entry(2, "agent", "no topic at all")]
    let divided = TopicDivider.insert(into: ChatItem.build(entries, groupingExchanges: true), titles: { _ in nil })
    #expect(dividers(divided).isEmpty)
}

@Test func anEntryWithNoTopicLeavesTheCurrentTopicAlone() {
    let entries = [topical(entry(1, "agent", "a"), "a"), entry(2, "user", "thanks", prompter: own), topical(entry(3, "agent", "a again"), "a")]
    let divided = TopicDivider.insert(into: ChatItem.build(entries, groupingExchanges: true), titles: { _ in "Nightly archive" })
    #expect(dividers(divided).count == 1)
}

@Test func aTellingLineIsAPlainAgentMessageUnderItsDivider() {
    // A routine's result: an agent line with the job's topic, no routine chrome, nothing before it in the flow.
    let divided = TopicDivider.insert(into: ChatItem.build([topical(entry(1, "agent", "Nightly archive can't reach Notion."), "job")],
                                                           groupingExchanges: true), titles: { _ in "Nightly archive" })
    #expect(dividers(divided) == ["job:Nightly archive"])
    #expect(MainChat.visible([topical(entry(1, "agent", "x"), "job")]).count == 1)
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
