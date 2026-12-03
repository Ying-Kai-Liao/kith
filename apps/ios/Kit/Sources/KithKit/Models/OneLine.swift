import Foundation

public extension String {
    /// A line that fits a row on its own: the first sentence, cut at a clause (comma, colon, dash) or a word when it is
    /// still longer than `limit`. Cut text gets no "…"; a row that truncates would show one, so the text is shortened
    /// before it gets there. A cut never ends on a function word ("and", "your", "of"…).
    func oneLine(limit: Int) -> String {
        var s = trimmingCharacters(in: .whitespacesAndNewlines)
        if let end = s.range(of: #"[.!?](\s|$)|\n"#, options: .regularExpression) { s = String(s[..<end.lowerBound]) }
        guard s.count > limit else { return s }
        let head = String(s.prefix(limit + 1))
        // The next character is a space when the prefix already ends on a whole word.
        let words = head.last == " " ? String(head.dropLast()) : head.lastIndex(of: " ").map { String(head[..<$0]) } ?? String(head.dropLast())
        var cut = words
        if let clause = cut.lastIndex(where: { ",;:–—".contains($0) }), cut.distance(from: cut.startIndex, to: clause) >= 8 {
            cut = String(cut[..<clause])
        }
        let junk = CharacterSet(charactersIn: " ,;:-–—")
        cut = cut.trimmingCharacters(in: junk)
        while let space = cut.lastIndex(of: " "), Self.functionWords.contains(cut[cut.index(after: space)...].lowercased()) {
            cut = String(cut[..<space]).trimmingCharacters(in: junk)
        }
        return cut
    }

    /// The same line at shrinking lengths, longest first and without repeats: a row picks the longest one its width
    /// holds (`ViewThatFits`), so it never has to end on "…".
    func oneLineCandidates(limits: [Int] = [60, 40, 30, 24, 18]) -> [String] {
        var out: [String] = []
        for candidate in [oneLine(limit: .max)] + limits.map({ oneLine(limit: $0) }) where !candidate.isEmpty && !out.contains(candidate) {
            out.append(candidate)
        }
        return out
    }

    private static let functionWords: Set<String> = ["and", "or", "the", "a", "an", "your", "to", "of", "in", "for", "with", "on", "from", "by"]

    /// A connector id as a name when the catalogue doesn't know it: `github` is "Github".
    var capitalisedFirst: String { prefix(1).uppercased() + dropFirst() }
}
