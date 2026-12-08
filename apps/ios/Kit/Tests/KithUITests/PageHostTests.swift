import Foundation
import Testing
import UIKit
@testable import KithUI

@MainActor @Suite struct PageHostTests {
    private let css = "/*css*/"
    private func page(_ name: String = "plan.html", _ text: String = "<p>hi</p>") -> PageHostPage {
        PageHostPage(fileName: name, bytes: Data(text.utf8), id: "p1")
    }

    // MARK: prelude

    @Test func aFragmentGetsTheWholePreludeThenItsOwnBytes() {
        let out = PageHostPrelude.compose(fileName: "plan.html", text: "<h1>Plan</h1>", css: css)
        #expect(out.hasPrefix("<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">"))
        #expect(out.contains("<style id=\"kith-base\">/*css*/</style>"))
        let mermaid = out.range(of: "kith-page://host/mermaid.min.js")
        let host = out.range(of: "kith-page://host/page-host.js")
        #expect(mermaid != nil && host != nil && mermaid!.lowerBound < host!.lowerBound)
        #expect(out.hasSuffix("</script><h1>Plan</h1>"))
        #expect(!out.contains("marked.min.js"))
    }

    @Test func aFullPageKeepsEverythingItHad() {
        let doc = "<!DOCTYPE html><html><head><meta name=\"viewport\" content=\"width=600\"><title>T</title></head><body>x</body></html>"
        let out = PageHostPrelude.compose(fileName: "a.HTML", text: doc, css: css)
        #expect(out.hasSuffix(doc))
        // The page's own viewport comes after ours, so it wins.
        #expect(out.range(of: "initial-scale=1")!.lowerBound < out.range(of: "width=600")!.lowerBound)
    }

    @Test func markdownIsWrappedWithItsLibrariesAndEscaped() {
        let md = "# Notes\n\n```html\n<script>alert(1)</script>\n<!-- x -->\n</SCRIPT>\n```\n"
        let out = PageHostPrelude.compose(fileName: "a&b.md", text: md, css: css)
        #expect(out.contains("kith-page://host/marked.min.js") && out.contains("kith-page://host/highlight.min.js"))
        #expect(out.contains("<title>a&amp;b.md</title>"))
        let start = out.range(of: "<script type=\"text/markdown\" id=\"kith-md\">")!
        let body = String(out[start.upperBound...])
        // The only real closing tag is the one the host adds.
        #expect(body.lowercased().components(separatedBy: "</script").count == 2)
        #expect(body.hasSuffix("</script>"))
        #expect(body.contains("<\\/script>"))
        #expect(!body.contains("<!--") && body.contains("<\\!--"))
    }

    @Test func textFallsBackToLatin1() {
        #expect(PageHostPrelude.text(from: Data("héllo".utf8)) == "héllo")
        #expect(PageHostPrelude.text(from: Data([0x68, 0xE9])) == "hé")
    }

    // MARK: the scheme

    @Test func hostFilesAreServedOnlyByTheFixedList() {
        let p = page()
        for name in PageHostFilesList.names {
            #expect(PageHostRoute.resolve(URL(string: "kith-page://host/\(name)")!, page: p) == .hostFile(name))
        }
        #expect(PageHostRoute.resolve(URL(string: "kith-page://host/secret.js")!, page: p) == .notFound)
        #expect(PageHostRoute.resolve(URL(string: "kith-page://host/")!, page: p) == .notFound)
        #expect(PageHostRoute.resolve(URL(string: "kith-page://host/../Info.plist")!, page: p) == .notFound)
        #expect(PageHostRoute.resolve(URL(string: "kith-page://host/Fixtures/c-notes.md")!, page: p) == .notFound)
    }

    @Test func aPageCanOnlyAskForItself() {
        let p = page()
        #expect(PageHostRoute.resolve(URL(string: "kith-page://p1/plan.html")!, page: p) == .page)
        #expect(PageHostRoute.resolve(URL(string: "kith-page://P1/plan.html#frag")!, page: p) == .page)
        #expect(PageHostRoute.resolve(URL(string: "kith-page://p1/")!, page: p) == .page)
        #expect(PageHostRoute.resolve(URL(string: "kith-page://p2/plan.html")!, page: p) == .refused)
        #expect(PageHostRoute.resolve(URL(string: "kith-page://p1/other.png")!, page: p) == .notFound)
        #expect(PageHostRoute.resolve(URL(string: "https://p1/plan.html")!, page: p) == .notFound)
        let spaced = page("my plan.html")
        #expect(PageHostRoute.resolve(spaced.url, page: spaced) == .page)
    }

    @Test func theHandlerAnswersWithTypesAndStatuses() {
        let scheme = PageHostScheme(page: page(), css: { "/*css*/" }, file: { $0 == "page-host.js" ? Data("js".utf8) : nil })
        let doc = scheme.answer(for: URL(string: "kith-page://p1/plan.html")!)
        #expect(doc.status == 200 && doc.mime == "text/html; charset=utf-8")
        #expect(String(data: doc.body, encoding: .utf8)!.hasSuffix("<p>hi</p>"))
        let js = scheme.answer(for: URL(string: "kith-page://host/page-host.js")!)
        #expect(js.status == 200 && js.mime == "text/javascript; charset=utf-8" && js.body == Data("js".utf8))
        #expect(scheme.answer(for: URL(string: "kith-page://host/page-host.css")!).status == 404)   // listed, but not in the bundle here
        #expect(scheme.answer(for: URL(string: "kith-page://host/nope.js")!).status == 404)
        #expect(scheme.answer(for: URL(string: "kith-page://p1/pic.png")!).status == 404)
        #expect(scheme.answer(for: URL(string: "kith-page://p9/plan.html")!).status == 403)
    }

    @Test func theBundleHoldsEveryListedFile() {
        for name in PageHostFilesList.names {
            #expect(PageHostFiles.data(named: name)?.isEmpty == false, "\(name)")
        }
        #expect(PageHostFiles.data(named: "Package.swift") == nil)
        #expect(PageHostFiles.fixture(named: "a-plan-review.html") != nil)
    }

    // MARK: navigation and messages

    @Test func navigationPolicy() {
        func decide(_ url: String, link: Bool = false) -> PageNavigationPolicy.Decision {
            PageNavigationPolicy.decide(URL(string: url), linkActivated: link, pageId: "p1")
        }
        #expect(decide("about:blank") == .allow)
        #expect(decide("kith-page://p1/plan.html") == .allow)
        #expect(decide("kith-page://p1/plan.html#top", link: true) == .allow)
        #expect(decide("kith-page://p2/plan.html") == .cancel)
        #expect(decide("kith-page://host/page-host.js") == .cancel)
        #expect(decide("https://example.com/a", link: true) == .openExternally)
        #expect(decide("http://example.com/a", link: true) == .openExternally)
        #expect(decide("https://example.com/frame") == .allow)
        for blocked in ["file:///etc/passwd", "tel:123", "mailto:a@b.c", "data:text/html,hi", "javascript:alert(1)", "kith://x"] {
            #expect(decide(blocked) == .cancel, "\(blocked)")
            #expect(decide(blocked, link: true) == .cancel, "\(blocked)")
        }
        #expect(PageNavigationPolicy.decide(nil, linkActivated: true, pageId: "p1") == .cancel)
    }

    @Test func messagesFromThePage() {
        #expect(PageHostMessage.parse(["type": "ready", "ground": "rgb(20, 22, 27)", "dark": true]) == .ready(ground: "rgb(20, 22, 27)", dark: true))
        guard case let .openDiagram(d)? = PageHostMessage.parse(["type": "openDiagram", "svg": "<svg/>", "title": "Flow", "dark": false]) else {
            Issue.record("not parsed"); return
        }
        #expect(d.svg == "<svg/>" && d.title == "Flow" && !d.dark)
        #expect(PageHostMessage.parse(["type": "openDiagram", "svg": ""]) == nil)
        #expect(PageHostMessage.parse(["type": "openDiagram", "svg": String(repeating: "x", count: PageHostMessage.maxSVG + 1)]) == nil)
        #expect(PageHostMessage.parse(["type": "unknown"]) == nil)
        #expect(PageHostMessage.parse("ready") == nil)
    }

    @Test func groundColours() {
        #expect(PageGround.color("rgb(255, 255, 255)") == UIColor(red: 1, green: 1, blue: 1, alpha: 1))
        #expect(PageGround.color("rgba(20, 22, 27, 1)") != nil)
        #expect(PageGround.color("rgba(0, 0, 0, 0)") == nil)
        #expect(PageGround.color("red") == nil)
        #expect(PageGround.color("rgb(300, 0, 0)") == nil)
        #expect(PageGround.color(nil) == nil)
    }

    // MARK: network rules

    @Test func theRuleListBlocksWhatAPageMayNotLoad() throws {
        let rules = try #require(JSONSerialization.jsonObject(with: Data(PageHostRules.json.utf8)) as? [[String: [String: String]]])
        let filters = rules.compactMap { $0["trigger"]?["url-filter"] }
        #expect(filters.count == rules.count && rules.allSatisfy { $0["action"]?["type"] == "block" })
        let regexes = try filters.map { try NSRegularExpression(pattern: $0, options: [.caseInsensitive]) }
        func blocked(_ url: String) -> Bool {
            regexes.contains { $0.firstMatch(in: url, range: NSRange(url.startIndex..., in: url)) != nil }
        }
        for url in ["http://example.com/a.png", "ws://example.com/s", "https://localhost/x", "https://localhost:8080/x", "https://127.0.0.1/x",
                    "wss://10.0.0.5/s", "https://192.168.1.2/", "https://169.254.169.254/latest", "https://[::1]/", "https://172.16.0.1/",
                    "https://172.31.255.1/", "https://printer.local/", "https://printer.local:631/", "https://0.0.0.0/",
                    "https://cdn.jsdelivr.net/npm/mermaid@10.9.1/dist/mermaid.min.js", "https://unpkg.com/mermaid/dist/mermaid.esm.min.mjs"] {
            #expect(blocked(url), "\(url)")
        }
        for url in ["https://example.com/a.png", "https://fonts.googleapis.com/css2?family=Inter", "wss://example.com/s", "data:image/png;base64,AA==",
                    "blob:kith-page://p1/abc", "kith-page://host/mermaid.min.js", "kith-page://p1/plan.html", "https://172.32.0.1/", "https://172.15.0.1/",
                    "https://localhost.example.com/", "https://example.com/?next=http://localhost", "https://example.com/local"] {
            #expect(!blocked(url), "\(url)")
        }
    }
}
