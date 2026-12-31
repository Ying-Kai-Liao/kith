import Foundation
import Testing
@testable import KithKit

// The @ list with a Chinese input method: the cases the Mac and web read too.

private struct Case: Decodable, Sendable {
    var draft: String
    var names: [String]
    var query: String?
    var matches: [String]
}

private let cases: [Case] = {
    let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        .appending(path: "../../../../desktop/src/shared/mention-cases.json").standardized
    return (try? JSONDecoder().decode([Case].self, from: Data(contentsOf: url))) ?? []
}()

@Test func theSharedMentionCasesAreThere() {
    #expect(cases.count > 25)
}

@Test(arguments: cases.indices) func aSharedMentionCase(_ i: Int) {
    let row = cases[i]
    let query = MentionList.query(row.draft)
    #expect(query == row.query, "\(row.draft)")
    let choices = row.names.map { MentionList.Choice(id: $0, name: $0, isPerson: true) }
    #expect((query.map { MentionList.filtered(choices, query: $0).map(\.name) } ?? []) == row.matches, "\(row.draft)")
}

// A name typed by hand with the full-width sign is plain words: nothing marks it and it wakes nobody.
@Test func aFullWidthSignTypedByHandStaysPlain() {
    #expect(Mentions.parts("\u{FF20}Ines hi", names: [.init("Ines")]) == [.init("\u{FF20}Ines hi")])
    #expect(!MentionList.wakes("\u{FF20}designer", agents: ["designer"]))
}
