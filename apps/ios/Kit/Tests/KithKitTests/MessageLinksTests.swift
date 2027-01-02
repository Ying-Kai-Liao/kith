import Foundation
import Testing
@testable import KithKit

// The cases the Mac and web read too: one list, so the two apps cannot drift.

private struct Case: Decodable, Sendable {
    var text: String
    var links: [String]
}

private let cases: [Case] = {
    let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        .appending(path: "../../../../desktop/src/shared/link-cases.json").standardized
    return (try? JSONDecoder().decode([Case].self, from: Data(contentsOf: url))) ?? []
}()

@Test func theSharedLinkCasesAreThere() {
    #expect(cases.count > 20)
}

@Test(arguments: cases.indices) func aSharedLinkCase(_ i: Int) {
    let found = MessageLinks.find(cases[i].text)
    #expect(found.map(\.text) == cases[i].links, "\(cases[i].text)")
    #expect(found.allSatisfy { ["http", "https"].contains($0.url.scheme) }, "\(cases[i].text)")
    #expect(found.allSatisfy { String(cases[i].text[$0.range]) == $0.text })
}

@Test func whatOpensIsTheTypedAddressWithAWebScheme() {
    #expect(MessageLinks.find("www.northgate.example/a5").first?.url.absoluteString == "https://www.northgate.example/a5")
    #expect(MessageLinks.find("HTTPS://northgate.example").first?.url.absoluteString == "https://northgate.example")
}

@Test func aWrittenLinkNeedsAWebSchemeAndWordsToSee() {
    let web = URL(string: "https://northgate.example")!
    #expect(MessageLinks.allowed(web, label: "their print guide"))
    #expect(MessageLinks.allowed(URL(string: "mailto:a@b.example")!, label: "write to us"))
    #expect(!MessageLinks.allowed(web, label: " \u{200B}\u{2060}"))
    #expect(!MessageLinks.allowed(web, label: ""))
    for other in ["javascript:alert(1)", "file:///etc/passwd", "kith://join/x", "tel:123", "/relative"] {
        #expect(!MessageLinks.allowed(URL(string: other)!, label: "words"), "\(other)")
    }
}

@Test func aLongMessageIsReadInStepWithItsLength() {
    let address = "https://northgate.example/a"
    let text = address + String(repeating: ")", count: 16_384)
    // This thread's processor time: a CI simulator can stop the whole process for a minute.
    let before = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
    let links = MessageLinks.find(text).map(\.text)
    let ms = (clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - before) / 1_000_000
    #expect(links == [address])
    #expect(ms < 1000, "\(ms) ms")
}
