import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func entry(_ seq: Int64, _ kind: String, _ text: String = "", prompter: EntryPrompter? = nil,
                   status: String? = nil, style: String? = nil, unanswered: Bool? = nil) -> Entry {
    var data = EntryData(text: text, status: status)
    data.final = kind == "agent" ? true : nil
    data.prompter = prompter
    data.style = style
    data.unanswered = unanswered
    return Entry(id: "e\(seq)", seq: seq, botId: "helper", rev: seq, kind: kind, turn: 1, data: data,
                 createdAt: seq * 1000, updatedAt: seq * 1000)
}

private func items(_ entries: [Entry]) -> [ChatItem] {
    ChatItem.build(entries, groupingExchanges: true)
}

/// What the folded list is made of: `run(n)` for a folded run of n rows, else the entry id.
private func shape(_ items: [ChatItem]) -> [String] {
    items.compactMap { (item: ChatItem) -> String? in
        if case let .entry(e, _) = item.kind { return e.id }
        if case let .othersRun(group) = item.kind { return "run(\(group.items.count))" }
        return nil
    }
}

/// The first folded run: `ChatItem.build` leads with a time separator, so the run is not always at index 0.
private func firstRun(_ items: [ChatItem]) -> ChatItem? {
    items.first { if case .othersRun = $0.kind { return true } else { return false } }
}

private let sam = EntryPrompter(kind: "person", name: "sam")
private let own = EntryPrompter(kind: "app")

@Test func oldEntriesWithoutPrompterNeverFold() {
    let list = items([entry(1, "user", "hi"), entry(2, "agent", "hello"), entry(3, "user", "more"), entry(4, "agent", "ok")])
    #expect(shape(OthersRun.fold(list, working: false)) == ["e1", "e2", "e3", "e4"])
}

@Test func ownPromptsAndTheirRepliesNeverFold() {
    let list = items([entry(1, "user", "a", prompter: own), entry(2, "agent", "b"),
                      entry(3, "user", "c", prompter: EntryPrompter(kind: "terminal")), entry(4, "agent", "d")])
    #expect(shape(OthersRun.fold(list, working: false)) == ["e1", "e2", "e3", "e4"])
}

@Test func aRunLastsUntilTheNextOwnPrompt() {
    let list = items([
        entry(1, "user", "a", prompter: own), entry(2, "agent", "b"),
        entry(3, "user", "from sam", prompter: sam), entry(4, "agent", "r1"),
        entry(5, "user", "from a manager", prompter: EntryPrompter(kind: "manager")), entry(6, "agent", "r2"),
        entry(7, "user", "mine again", prompter: own), entry(8, "agent", "r3"),
    ])
    // One line for everyone who prompted (sam, then the manager) until the next own prompt.
    #expect(shape(OthersRun.fold(list, working: false)) == ["e1", "e2", "run(4)", "e7", "e8"])
}

@Test func anUnknownPrompterEndsARunAndStaysVisible() {
    let list = items([entry(1, "user", "x", prompter: sam), entry(2, "agent", "y"),
                      entry(3, "user", "old"), entry(4, "agent", "z"),
                      entry(5, "user", "new kind", prompter: EntryPrompter(kind: "robot"))])
    #expect(shape(OthersRun.fold(list, working: false)) == ["run(2)", "e3", "e4", "e5"])
}

@Test func aRunOfOneMessageStillFolds() {
    let list = items([entry(1, "user", "x", prompter: EntryPrompter(kind: "schedule", name: "daily digest"))])
    let folded = OthersRun.fold(list, working: false)
    #expect(shape(folded) == ["run(1)"])
    guard let run = firstRun(folded), case let .othersRun(group) = run.kind else {
        Issue.record("no run")
        return
    }
    #expect(group.line.headline == "Worked with daily digest")
    #expect(group.line.detail == "")
}

@Test func anAskInsideARunShowsUnderTheFoldLine() {
    var pending = entry(4, "permission", "run tests", status: "pending")
    pending.data.title = "cargo test"
    let list = items([entry(1, "user", "x", prompter: sam), entry(2, "agent", "r1"),
                      entry(3, "agent", "can you confirm?", unanswered: true), pending,
                      entry(5, "notice", "boom", style: "error"), entry(6, "agent", "r2")])
    #expect(shape(OthersRun.fold(list, working: false)) == ["run(3)", "e3", "e4", "e5"])
}

@Test func anAnsweredCardFoldsWithTheRun() {
    let list = items([entry(1, "user", "x", prompter: sam), entry(2, "permission", "ok", status: "answered"), entry(3, "agent", "r")])
    #expect(shape(OthersRun.fold(list, working: false)) == ["run(3)"])
}

@Test func theRunAtTheEndOfTheChatIsLiveWhileAgentWorksOrStreams() {
    let done = items([entry(1, "user", "x", prompter: EntryPrompter(kind: "agent", name: "coder")), entry(2, "agent", "r")])
    func live(_ list: [ChatItem], working: Bool) -> Bool {
        guard let run = firstRun(OthersRun.fold(list, working: working)), case let .othersRun(group) = run.kind else { return false }
        return group.line.live
    }
    #expect(!live(done, working: false))
    #expect(live(done, working: true))
    let streaming = items([entry(1, "user", "x", prompter: sam), entry(2, "agent", "wri", status: "streaming")])
    #expect(live(streaming, working: false))
}

@Test func severalPromptersShareOneRunAndOneLine() {
    let list = items([entry(1, "user", "a", prompter: sam), entry(2, "agent", "r"),
                      entry(3, "user", "b", prompter: sam), entry(4, "agent", "r2"),
                      entry(5, "user", "c", prompter: EntryPrompter(kind: "agent", name: "writer")), entry(6, "agent", "r3")])
    let folded = OthersRun.fold(list, working: false)
    #expect(shape(folded) == ["run(6)"])
    guard let run = firstRun(folded), case let .othersRun(group) = run.kind else { Issue.record("no run"); return }
    #expect(group.line.who == ["sam", "writer"])
    #expect(group.line.replies == 3)
}

@Test func newEntriesJoiningARunKeepItsRowAndUpdateTheCount() {
    let first = items([entry(1, "user", "x", prompter: sam), entry(2, "agent", "r")])
    let more = items([entry(1, "user", "x", prompter: sam), entry(2, "agent", "r"),
                      entry(3, "user", "y", prompter: sam), entry(4, "agent", "r2")])
    let a = OthersRun.fold(first, working: false)
    let b = OthersRun.fold(more, working: false)
    #expect(a[0].id == b[0].id)
    #expect(shape(a) == ["run(2)"])
    #expect(shape(b) == ["run(4)"])
}

@Test func aFoldedRunHoldsItsEntriesForJumpsAndSearch() {
    let folded = OthersRun.fold(items([entry(1, "user", "x", prompter: sam), entry(2, "agent", "r"),
                                       entry(3, "user", "mine", prompter: own)]), working: false)
    let run = firstRun(folded)
    #expect(run?.holds(entry: "e2") == true)
    #expect(run?.holds(entry: "e3") == false)
}

@Test func promptersAreNamedForTheLine() {
    let names = PromptNames()
    #expect(names.label(EntryPrompter(kind: "agent", name: "coder")) == "coder")
    #expect(names.label(EntryPrompter(kind: "agent")) == "an agent")
    #expect(names.label(EntryPrompter(kind: "manager")) == "a flow manager")
    #expect(names.label(EntryPrompter(kind: "schedule")) == "a schedule")
    #expect(names.label(EntryPrompter(kind: "person")) == "someone")
    #expect(PromptNames(resolve: { _ in "Dex" }).label(EntryPrompter(kind: "agent", name: "dex-1")) == "Dex")
}

@Test func prompterDecodesAndOldEntriesLackIt() throws {
    let with = try JSONDecoder().decode(EntryData.self, from: Data(#"{"text":"hi","prompter":{"kind":"schedule","name":"digest"}}"#.utf8))
    #expect(with.prompter == EntryPrompter(kind: "schedule", name: "digest"))
    let without = try JSONDecoder().decode(EntryData.self, from: Data(#"{"text":"hi"}"#.utf8))
    #expect(without.prompter == nil)
}
