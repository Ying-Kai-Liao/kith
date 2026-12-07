import Foundation
import Testing

/// Kai's rule (2026-12-07): no he/she/her/him/they/them/their about a person in app text. Name the person or rephrase.
/// A line may keep one when it is about an agent, a bot or a thing: end it with `// pronoun-ok: <why>`.
@Suite struct PronounScanTests {
    private static let words = try! NSRegularExpression(
        pattern: #"\b(he|she|her|hers|him|his|they|them|their|theirs|themselves)\b"#, options: .caseInsensitive)

    /// The text of the string literals on one line, with `\( … )` interpolations left out (their code is not copy).
    static func literalText(_ line: String) -> [String] {
        var out: [String] = []
        var current = ""
        var inString = false
        var depth = 0 // parentheses inside an interpolation
        var escaped = false
        var chars = Array(line)[...]
        while let c = chars.popFirst() {
            if depth > 0 {
                if c == "(" { depth += 1 } else if c == ")" { depth -= 1 }
                continue
            }
            if !inString {
                if c == "\"" { inString = true; current = "" }
                continue
            }
            if escaped {
                escaped = false
                if c == "(" { depth = 1 }
            } else if c == "\\" {
                escaped = true
            } else if c == "\"" {
                inString = false
                out.append(current)
            } else {
                current.append(c)
            }
        }
        return out
    }

    @Test func noPersonPronounsInAppStrings() throws {
        // …/apps/ios/Kit/Tests/KithKitTests/PronounScanTests.swift -> …/apps/ios
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
        let skip: Set<String> = ["Tests", "mermaid", ".build"]
        // Deleted by the people-share retire PR; skipped so this test does not hold it up.
        let retiring: Set<String> = ["PeopleView.swift", "SharingView.swift"]
        var hits: [String] = []
        let files = try #require(FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil))
        for case let url as URL in files {
            if url.pathExtension != "swift" || url.lastPathComponent.hasSuffix(".gen.swift") { continue }
            if !skip.isDisjoint(with: url.pathComponents) || retiring.contains(url.lastPathComponent) { continue }
            guard let text = try? String(contentsOf: url, encoding: .utf8) else { continue }
            for (i, line) in text.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
                let s = String(line)
                if s.contains("pronoun-ok") || s.trimmingCharacters(in: .whitespaces).hasPrefix("//") { continue }
                let found = Self.literalText(s).contains { Self.words.firstMatch(in: $0, range: NSRange($0.startIndex..., in: $0)) != nil }
                if found { hits.append("\(url.path.replacingOccurrences(of: root.path + "/", with: "")):\(i + 1)") }
            }
        }
        #expect(hits.isEmpty, "Person pronouns in app text (name the person, or end the line with `// pronoun-ok: <why>`): \(hits.joined(separator: ", "))")
    }

    @Test func literalTextSkipsInterpolations() {
        #expect(Self.literalText(#"x("\(theirs.count == 1 ? "is" : "are") shared with you")"#) == [" shared with you"])
        #expect(Self.literalText(#"Text("Let her in") // them"#) == ["Let her in"])
    }
}
