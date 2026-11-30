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
}
