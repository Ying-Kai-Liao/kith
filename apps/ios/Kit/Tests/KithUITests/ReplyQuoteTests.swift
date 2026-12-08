import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func message(_ id: String, _ kind: String = "agent", seq: Int64, text: String?) -> Entry {
    Entry(id: id, seq: seq, botId: "b", threadId: nil, rev: seq, kind: kind, turn: 1, data: EntryData(text: text), createdAt: seq * 1000, updatedAt: 0)
}

@Test func aMessageWithoutAQuoteIsAllBody() {
    let parts = ReplyQuote.split("Just a message")
    #expect(parts.quote == nil)
    #expect(parts.body == "Just a message")
}

@Test func aQuoteAndABodySplit() {
    let parts = ReplyQuote.split(ReplyQuote.compose(quote: "Done at 3 am", text: "Great, thanks"))
    #expect(parts.quote == "Done at 3 am")
    #expect(parts.body == "Great, thanks")
}

@Test func aMultiLineQuoteAndABodyWithBlankLinesSplit() {
    let parts = ReplyQuote.split("> first\n> second\n\nBody one\n\nBody two")
    #expect(parts.quote == "first\nsecond")
    #expect(parts.body == "Body one\n\nBody two")
}

@Test func aGreaterThanWithoutABlankLineIsNotAReplyQuote() {
    let text = "> a markdown quote\nand the next line"
    #expect(ReplyQuote.split(text).quote == nil)
    #expect(ReplyQuote.split(text).body == text)
    // Nothing typed after it: not a reply either.
    #expect(ReplyQuote.split("> only a quote\n\n").quote == nil)
}

@Test func markdownMarkersAreLeftOutOfAQuoteLine() {
    #expect(ReplyQuote.line(of: message("a", seq: 1, text: "## Plan\n1. one")) == "Plan")
    #expect(ReplyQuote.line(of: message("a", seq: 1, text: "- **Bold** and `code`")) == "Bold and code")
    #expect(ReplyQuote.line(of: message("a", seq: 1, text: "> quoted words")) == "quoted words")
    #expect(ReplyQuote.line(of: message("a", seq: 1, text: "3. third")) == "third")
    #expect(ReplyQuote.line(of: message("a", seq: 1, text: "```\ncode line\n```")) == "code line")
}

@Test func aReplyQuotesWhatWasTypedNotItsQuote() {
    let reply = message("r", "user", seq: 3, text: "> older\n\nMy answer\nmore")
    #expect(ReplyQuote.line(of: reply) == "My answer")
}

@Test func theGistFoldCountsTheBodyNotTheQuote() {
    let body = "Thanks. One more thing."
    let text = ReplyQuote.compose(quote: "line one\nline two\nline three\nline four\nline five", text: body)
    #expect(OwnGist.folded(text) != nil)
    #expect(OwnGist.folded(ReplyQuote.split(text).body) == nil)
    let long = "First sentence of it.\nsecond\nthird\nfourth\nfifth"
    let folded = OwnGist.folded(ReplyQuote.split(ReplyQuote.compose(quote: "q", text: long)).body)
    #expect(folded?.gist == "First sentence of it.")
    #expect(folded?.lines == 5)
}

@Test func theOriginalIsTheNewestEarlierMessageThatQuotesAsTheSameLine() {
    let entries = [
        message("old", seq: 1, text: "## Plan\nstep"),
        message("mid", seq: 2, text: "Plan"),
        message("ask", "user", seq: 3, text: "Do it"),
        message("reply", "user", seq: 4, text: "> Plan\n\nYes"),
        message("later", seq: 5, text: "Plan"),
    ]
    #expect(ReplyQuote.original(of: "Plan", before: "reply", in: entries)?.id == "mid")
    #expect(ReplyQuote.original(of: "Nothing like it", before: "reply", in: entries) == nil)
}

@Test func aCutQuoteStillFindsItsOriginal() {
    let long = String(repeating: "a", count: 300)
    let entries = [message("o", seq: 1, text: long), message("r", "user", seq: 2, text: "reply")]
    let quote = ReplyQuote.line(of: entries[0])!
    #expect(quote.hasSuffix("…"))
    #expect(ReplyQuote.original(of: quote, before: "r", in: entries)?.id == "o")
    #expect(ReplyQuote.original(of: String(quote.dropLast()), before: "r", in: entries)?.id == "o")
}

@Test func aListPreviewLeavesTheQuoteOut() {
    #expect(MessagePreview.text("> Done at 3 am\n\nGreat, thanks") == "Great, thanks")
    #expect(MessagePreview.text("> plain quote\nnot a reply") == "plain quote")
}

@Test func theReplyReplacesAndNamesWhatItQuotes() {
    #expect(ReplyQuoteCard.label(name: "Ada", mine: false) == "Replying to Ada")
    #expect(ReplyQuoteCard.label(name: "You", mine: true) == "Replying to your message")
}
