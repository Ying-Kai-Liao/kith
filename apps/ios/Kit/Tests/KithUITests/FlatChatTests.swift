import Foundation
import Testing
@testable import KithKit
@testable import KithUI

// The chat is flat (docs/design/DESIGN.md "Room chat"): replies sit in the main chat in time order; tool calls never show. A
// bot's task is the exception: its first message and thread fold into one card where the task started (TaskCard).

private func threadIds(_ items: [ChatItem], of root: String) -> [String] {
    for item in items { if case let .task(r, thread) = item.kind, r.id == root { return thread.map(\.id) } }
    return []
}

private func flat(_ id: String, _ kind: String, at: Int64, thread: String? = nil, text: String? = nil, final: Bool? = nil,
                  task: Bool? = nil) -> Entry {
    var data = EntryData(text: text)
    data.final = final
    data.task = task
    if kind == "tool" { data.toolKind = "execute"; data.title = "swift test"; data.status = "completed" }
    return Entry(id: id, seq: at, botId: "b", threadId: thread, rev: at, kind: kind, turn: 1, data: data, createdAt: at * 1000, updatedAt: 0)
}

private func rowIds(_ items: [ChatItem]) -> [String] {
    items.compactMap {
        switch $0.kind {
        case .entry, .task: $0.id
        default: nil
        }
    }
}

@Test func theFlatChatInterleavesEveryThreadsRepliesAndToolsByTime() {
    let entries = [
        flat("t1", "user", at: 10, text: "Fix it", task: true),
        flat("c1", "agent", at: 25, text: "Side note", final: true),
        flat("r1", "tool", at: 12, thread: "t1"),
        flat("r2", "agent", at: 20, thread: "t1", text: "Fixed.", final: true),
        flat("t2", "user", at: 30, text: "Thanks", task: true),
        flat("r3", "agent", at: 40, thread: "t2", text: "Welcome", final: true),
        flat("th", "thought", at: 11, thread: "t1", text: "hm"),
    ]
    let items = ChatItem.build(entries, groupingExchanges: true)
    // Each task is one card at its first message; its replies and tools sit inside it, by time.
    #expect(rowIds(items) == ["t1", "c1", "t2"])
    #expect(threadIds(items, of: "t1") == ["th", "r1", "r2"])
    #expect(threadIds(items, of: "t2") == ["r3"])
}

@Test func theFlatChatShowsEachReplyOnceAndNoToolRows() {
    let tools = (1...7).map { flat("x\($0)", "tool", at: 100 + Int64($0), thread: "t1") }
    let reply = flat("done", "agent", at: 200, thread: "t1", text: "Done", final: true)
    // The reply arrives in the chat's entries and again from the thread fetch.
    let items = ChatItem.build([flat("t1", "user", at: 99, text: "Go", task: true)] + tools + [reply, reply], groupingExchanges: true)
    #expect(rowIds(items) == ["t1"])
    let thread = threadIds(items, of: "t1")
    #expect(thread.filter { $0 == "done" }.count == 1)
    guard case let .task(_, entries)? = items.first(where: { $0.id == "t1" })?.kind else { Issue.record("no card"); return }
    #expect(ThreadFeed.replies(entries).map(\.id) == ["done"])
}

private func mcp(_ id: String, _ at: Int64, _ title: String, status: String? = "completed") -> Entry {
    var e = flat(id, "tool", at: at)
    e.data.toolKind = nil
    e.data.title = title
    e.data.status = status
    return e
}

@Test func toolEntriesMakeNoRowInTheFlatChat() {
    let send = mcp("s1", 10, "Used mcp__kith-files__send_file")
    let failing = mcp("x2", 12, "Failing", status: "failed")
    let running = mcp("x3", 13, "Going", status: nil)
    let items = ChatItem.build([flat("u", "user", at: 5, text: "Hi"), send, flat("x", "tool", at: 11), failing, running,
                                flat("a", "agent", at: 20, text: "Here", final: true)], groupingExchanges: true)
    #expect(rowIds(items) == ["u", "a"])
    // Agent messages split only by tools group as one author run.
    let two = ChatItem.build([flat("a1", "agent", at: 1, text: "One", final: true), flat("x", "tool", at: 2),
                              flat("a2", "agent", at: 3, text: "Two", final: true)], groupingExchanges: true)
    let starts = two.compactMap { item -> Bool? in if case let .entry(_, start) = item.kind { start } else { nil } }
    #expect(starts == [true, false])
}

@Test func aPendingCardInATasksThreadShowsOnTheTasksCard() {
    var card = flat("p1", "permission", at: 50, thread: "t1")
    card.data.status = "pending"
    let items = ChatItem.build([flat("t1", "user", at: 49, text: "Run it", task: true), card], groupingExchanges: true)
    #expect(rowIds(items) == ["t1"])
    #expect(threadIds(items, of: "t1") == ["p1"])
}

@Test func yourOwnTaskMessageKeepsItsRowIdInTheFlatChat() {
    var mine = flat("srv", "user", at: 5, text: "Hi", task: true)
    mine.data.clientNonce = "n1"
    #expect(ChatItem.build([mine], groupingExchanges: true).contains { $0.id == "user-n1" })
}

@Test func replyQuotesTheFirstLineAsABlockquote() {
    let message = flat("m", "agent", at: 1, text: "\n  First line  \nsecond line", final: true)
    #expect(ReplyQuote.line(of: message) == "First line")
    #expect(ReplyQuote.compose(quote: "First line", text: "Yes please") == "> First line\n\nYes please")
    #expect(ReplyQuote.compose(quote: nil, text: "Yes please") == "Yes please")
    #expect(ReplyQuote.line(of: flat("f", "agent", at: 1, final: true)) == nil)
    let long = flat("l", "agent", at: 1, text: String(repeating: "a", count: 300), final: true)
    #expect(ReplyQuote.line(of: long)?.count == ReplyQuote.maxLength + 1)
}

@Test func aSearchResultFindsItsRowInTheFlatChat() {
    var mine = flat("srv-1", "user", at: 10, text: "Fix it", task: true)
    mine.data.clientNonce = "n1"
    let entries = [mine, flat("r1", "tool", at: 12, thread: "srv-1"), flat("r2", "agent", at: 20, thread: "srv-1", text: "Fixed.", final: true)]
    let items = ChatItem.build(entries, groupingExchanges: true)
    func row(_ entry: String) -> String? { items.first { $0.holds(entry: entry) }?.id }
    // A task's replies are found on its card; a sent message keeps its user-<nonce> row.
    #expect(row("r2") == "user-n1")
    #expect(row("srv-1") == "user-n1")
    #expect(row("user-n1") == "user-n1")
    #expect(row("nope") == nil)
}
