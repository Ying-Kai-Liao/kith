import Foundation

/// The designer's subtitle rule: a row's second line is a whole phrase or nothing. Candidates, longest first, are the
/// first sentence and its first clause (two words or more). The view shows the first that fits one line at the row's real
/// width, and no line at all when none does. Never an ellipsis, never a cut mid-phrase, never two lines.
public enum SubtitleRule {
    /// Words that end in a full stop without ending the sentence.
    private static let abbreviations: Set<String> = ["e.g.", "i.e.", "etc.", "vs.", "approx.", "incl."]

    /// The candidates in the order they are tried; empty when there is nothing to show.
    public static func candidates(_ description: String?) -> [String] {
        let sentence = firstSentence(description)
        guard !sentence.isEmpty else { return [] }
        guard let clause = firstClause(sentence) else { return [sentence] }
        return [sentence, clause]
    }

    /// The first sentence without its closing stop; "v1.2" and "e.g." do not end it.
    static func firstSentence(_ description: String?) -> String {
        let words = (description ?? "").split(whereSeparator: \.isWhitespace).map(String.init)
        var taken: [String] = []
        for word in words {
            taken.append(word)
            if let last = word.last, ".!?".contains(last), !abbreviations.contains(word.lowercased()) { break }
        }
        var line = taken.joined(separator: " ")
        while let last = line.last, ".!? ".contains(last) { line.removeLast() }
        return line
    }

    /// The sentence up to its first `,` `;` `—` or `(`, when that leaves at least two words.
    static func firstClause(_ sentence: String) -> String? {
        let chars = Array(sentence)
        var end: Int?
        for (i, ch) in chars.enumerated() {
            // A comma inside a number ("1,000") is not a clause break.
            let commaInNumber = ch == "," && i + 1 < chars.count && chars[i + 1].isNumber
            if (ch == "," && !commaInNumber) || ch == ";" || ch == "—" || ch == "(" { end = i; break }
        }
        guard let end else { return nil }
        let clause = String(chars[..<end]).trimmingCharacters(in: .whitespaces)
        return clause.split(separator: " ").count >= 2 ? clause : nil
    }
}
