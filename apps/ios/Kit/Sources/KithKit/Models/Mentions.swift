/// The "@Name"s in what a person typed in a group with people, cut out so they can be marked (the same rule as Mac and web).
public enum Mentions {
    public struct Name: Equatable, Sendable {
        public var name: String
        /// The reader's own name.
        public var you: Bool

        public init(_ name: String, you: Bool = false) {
            self.name = name
            self.you = you
        }
    }

    public struct Part: Equatable, Sendable {
        public enum Mark: Equatable, Sendable { case other, you }

        public var text: String
        public var mark: Mark?

        public init(_ text: String, _ mark: Mark? = nil) {
            self.text = text
            self.mark = mark
        }
    }

    /// A stand-in ("A guest", "The owner", "You") is no name: it is neither marked nor offered.
    public static func isName(_ name: String) -> Bool {
        !name.trimmingCharacters(in: .whitespaces).isEmpty && name != PersonName.nobody && name != "The owner" && name != "You"
    }

    /// Whole names only, the longest first; the middle of an address is left alone.
    public static func parts(_ text: String, names: [Name]) -> [Part] {
        let named = names.filter { isName($0.name) }.sorted { $0.name.count > $1.name.count }
        // ASCII only, so that a name directly after or before Chinese text still counts.
        func word(_ c: Character, _ also: String) -> Bool { c.isASCII && (c.isLetter || c.isNumber || also.contains(c)) }
        var parts: [Part] = []
        var from = text.startIndex
        var at = text.startIndex
        while let found = text[at...].firstIndex(of: "@") {
            at = text.index(after: found)
            if found < from || (found > text.startIndex && word(text[text.index(before: found)], "_.")) { continue }
            let rest = text[at...]
            guard let who = named.first(where: { name in
                rest.hasPrefix(name.name) && rest.dropFirst(name.name.count).first.map { !word($0, "_-") } != false
            }) else { continue }
            if found > from { parts.append(Part(String(text[from..<found]))) }
            from = text.index(at, offsetBy: who.name.count)
            parts.append(Part(String(text[found..<from]), who.you ? .you : .other))
        }
        if from < text.endIndex { parts.append(Part(String(text[from...]))) }
        return parts
    }
}
