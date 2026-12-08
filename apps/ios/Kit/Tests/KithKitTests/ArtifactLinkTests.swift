import Foundation
import Testing
@testable import KithKit

struct ArtifactLinkTests {
    private let url = "https://claude.ai/artifact/abc123"

    @Test func bareLinkInASentenceBecomesTitleAndOneCard() {
        let r = ArtifactLinks.process("Have a look at \(url). Thanks", complete: true)
        #expect(r.links.map(\.slug) == ["abc123"])
        #expect(r.links[0].title == "A page")
        #expect(r.text == "Have a look at A page. Thanks")
    }

    @Test func labelledLinkKeepsItsMarkdownAndNamesTheCard() {
        let r = ArtifactLinks.process("See [Q3 plan](\(url)) now", complete: true)
        #expect(r.links.map(\.title) == ["Q3 plan"])
        #expect(r.text == "See [Q3 plan](\(url)) now")
    }

    @Test func lineWithOnlyTheLinkIsRemoved() {
        let r = ArtifactLinks.process("Done.\n\nPage: \(url)\n", complete: true)
        #expect(r.text == "Done.")
        #expect(r.links.count == 1)
        #expect(ArtifactLinks.process("Done.\n- \(url)", complete: true).text == "Done.")
    }

    @Test func sameSlugTwiceIsOneCardAndTakesTheLabel() {
        let r = ArtifactLinks.process("\(url) is ready, see [Plan](\(url)?x=1)", complete: true)
        #expect(r.links.count == 1)
        #expect(r.links[0].title == "Plan")
        #expect(r.text.hasPrefix("Plan is ready"))
    }

    @Test func twoPagesKeepOrder() {
        let r = ArtifactLinks.process("a https://claude.ai/artifact/one and https://www.claude.ai/artifact/two", complete: true)
        #expect(r.links.map(\.slug) == ["one", "two"])
    }

    @Test func streamingWaitsForTheUrlToEnd() {
        let growing = ArtifactLinks.process("Here: https://claude.ai/artifact/ab", complete: false)
        #expect(growing.links.isEmpty)
        #expect(growing.text == "Here: https://claude.ai/artifact/ab")
        let done = ArtifactLinks.process("Here: https://claude.ai/artifact/abc\nmore", complete: false)
        #expect(done.links.count == 1)
    }

    @Test func otherLinksAndCodeAreLeftAlone() {
        let text = "Read https://claude.ai/docs and https://example.com/artifact/x\n```\n\(url)\n```"
        let r = ArtifactLinks.process(text, complete: true)
        #expect(r.links.isEmpty)
        #expect(r.text == text)
    }

    @Test func slugParsing() {
        #expect(ArtifactLinks.slug(of: "https://claude.ai/public/artifacts/zz9")?.slug == "zz9")
        #expect(ArtifactLinks.slug(of: "https://claude.ai/artifact/")?.slug == nil)
        #expect(ArtifactLinks.slug(of: "https://evil.com/artifact/x") == nil)
    }

    @Test func htmlFilesAndTitles() {
        #expect(ArtifactLinks.isHTMLFile("Report.HTML"))
        #expect(ArtifactLinks.isHTMLFile("a.htm"))
        #expect(!ArtifactLinks.isHTMLFile("a.png"))
        #expect(ArtifactLinks.pageTitle(fileName: "weekly-review.html") == "weekly-review")
        #expect(ArtifactLinks.pageTitle(fileName: "x.HTM") == "x")
        #expect(ArtifactLinks.pageTitle(fileName: ".html") == ".html")
        #expect(ArtifactLinks.pageTitle(fileName: "notes.md") == "notes")
        #expect(ArtifactLinks.isMarkdownFile("Notes.MD") && ArtifactLinks.isPageFile("a.md") && ArtifactLinks.isPageFile("a.htm"))
        #expect(!ArtifactLinks.isPageFile("a.txt"))
    }
}
