import Foundation
import Testing
@testable import KithKit

struct FeedAttachmentTests {
    private func attachment(type: String, name: String) -> FeedAttachment? {
        let file: HostContract.JSONValue = .object([
            "id": .string("6f1c1d0e-0000-4000-8000-000000000001"), "name": .string(name),
            "size": .int(10), "sha256": .string("abc"),
        ])
        return FeedAttachment(.object(["type": .string(type), "file": file]))
    }

    @Test func htmlFileReadsAsPage() {
        for name in ["review.html", "Review.HTM"] {
            guard case let .page(file, shot, version)? = attachment(type: "file", name: name) else {
                Issue.record("\(name) did not read as a page")
                continue
            }
            #expect(file?.name == name)
            #expect(shot == nil)
            #expect(version == "abc")
        }
    }

    @Test func otherFileStaysFile() {
        guard case .file? = attachment(type: "file", name: "notes.pdf") else {
            Issue.record("not a file")
            return
        }
    }

    private func rows(_ items: [HostContract.JSONValue]) -> HostContract.JSONValue {
        .object(["id": .string("n"), "type": .string("rows"), "fallback": .string("News"), "items": .array(items)])
    }

    @Test func blocksDecode() {
        let item: HostContract.JSONValue = .object([
            "title": .string("A story"), "trail": .string("Src · a.example"),
            "open": .object(["to": .string("url"), "href": .string("https://a.example/x")]),
        ])
        let a = FeedAttachment(.object(["type": .string("blocks"), "blocks": .array([rows([item])]), "twin": .string("News")]))
        guard case let .blocks(blocks, twin)? = a, case let .rows(r)? = blocks.first.map(\.body) else {
            Issue.record("not blocks: \(String(describing: a))")
            return
        }
        #expect(twin == "News")
        #expect(r.items.first?.open?.href == "https://a.example/x")
    }

    @Test func unknownBlockTypeKeepsItsFallback() {
        let odd: HostContract.JSONValue = .object(["id": .string("z"), "type": .string("hologram"), "fallback": .string("Plain words")])
        guard case let .blocks(blocks, _)? = FeedAttachment(.object(["type": .string("blocks"), "blocks": .array([odd]), "twin": .string("t")])) else {
            Issue.record("not blocks")
            return
        }
        #expect(blocks.first?.fallback == "Plain words")
    }

    @Test func emptyBlocksKeepTheTwinAndNothingAtAllIsUnknown() {
        #expect(FeedAttachment(.object(["type": .string("blocks"), "blocks": .array([]), "twin": .string("Only text")])) == .blocks([], twin: "Only text"))
        #expect(FeedAttachment(.object(["type": .string("blocks"), "blocks": .string("bad")])) == .unknown)
    }

    @Test func oldKindsUnchanged() {
        #expect(FeedAttachment(.object(["type": .string("link"), "url": .string("https://a.example")])) == .link(URL(string: "https://a.example")!))
        #expect(FeedAttachment(.object(["type": .string("hologram")])) == .unknown)
    }
}
