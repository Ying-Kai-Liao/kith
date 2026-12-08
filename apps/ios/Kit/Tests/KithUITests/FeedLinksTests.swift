import Foundation
import Testing
@testable import KithUI

struct FeedLinksTests {
    private func url(_ s: String) -> URL { URL(string: s)! }

    @Test func bareHttpsBecomesLinkShownAsHostAndPath() {
        let segs = FeedLinks.segments("See https://www.example.com/a/b?x=1 now")
        #expect(segs == [.text("See "), .link(label: "example.com/a/b", url: url("https://www.example.com/a/b?x=1"), bare: true), .text(" now")])
    }

    @Test func trailingPunctuationStaysOutOfTheLink() {
        let segs = FeedLinks.segments("Read https://example.com/x.")
        #expect(segs == [.text("Read "), .link(label: "example.com/x", url: url("https://example.com/x"), bare: true), .text(".")])
    }

    @Test func markdownLabelShownAsWritten() {
        let segs = FeedLinks.segments("Open [the report](https://claude.ai/public/artifacts/abc) please")
        #expect(segs == [.text("Open "), .link(label: "the report", url: url("https://claude.ai/public/artifacts/abc"), bare: false), .text(" please")])
    }

    @Test func httpAndOtherSchemesStayText() {
        for line in ["go to http://example.com/a", "[x](http://example.com)", "ftp://example.com", "mailto:a@b.co"] {
            #expect(FeedLinks.segments(line) == [.text(line)])
        }
    }

    @Test func longBareUrlIsCutWithEllipsis() {
        let shown = FeedLinks.shorten("https://example.com/" + String(repeating: "a", count: 60))
        #expect(shown.count == 33)
        #expect(shown.hasSuffix("…"))
        #expect(shown.hasPrefix("example.com/aaa"))
        #expect(FeedLinks.shorten("https://example.com/") == "example.com")
    }

    @Test func captionNamesClaudeArtifactsElseTheDomain() {
        #expect(FeedLinks.caption(url("https://claude.ai/public/artifacts/abc")) == "Claude artifact")
        #expect(FeedLinks.caption(url("https://www.github.com/a/b")) == "github.com")
    }

    @Test func routeFollowsTheLinkRule() {
        let claude = url("https://claude.ai/public/artifacts/abc")
        let other = url("https://example.com/x")
        #expect(FeedLinkRoute.decide(other, isKith: true, appClaims: true) == .kith)
        #expect(FeedLinkRoute.decide(other, isKith: false, appClaims: true) == .app)
        #expect(FeedLinkRoute.decide(claude, isKith: false, appClaims: true) == .app)
        #expect(FeedLinkRoute.decide(claude, isKith: false, appClaims: false) == .safariApp)
        #expect(FeedLinkRoute.decide(other, isKith: false, appClaims: false) == .inApp)
    }

    @MainActor @Test func replyQuotesTheTitleFirstLine() {
        #expect(FeedReplyBar.quote("Build is green\nmore") == "Build is green")
        #expect(FeedReplyBar.quote("  \n ") == nil)
    }
}
