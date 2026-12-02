import Foundation

public extension String {
    /// A line that fits a row on its own: the first sentence, cut at a word when it is still longer than `limit`. Cut
    /// text gets no "…"; a row that truncates would show one, so the text is shortened before it gets there.
    func oneLine(limit: Int) -> String {
        var s = trimmingCharacters(in: .whitespacesAndNewlines)
        if let end = s.range(of: #"[.!?](\s|$)|\n"#, options: .regularExpression) { s = String(s[..<end.lowerBound]) }
        guard s.count > limit else { return s }
        var cut = String(s.prefix(limit))
        if let space = cut.lastIndex(of: " ") { cut = String(cut[..<space]) }
        return cut.trimmingCharacters(in: CharacterSet(charactersIn: " ,;:-–—"))
    }

    /// A connector id as a name when the catalogue doesn't know it: `github` is "Github".
    var capitalisedFirst: String { prefix(1).uppercased() + dropFirst() }
}
