import Foundation

/// The row of names over the box in a group with people: who is offered, in what order, and what picking one types.
public enum MentionList {
    public struct Choice: Equatable, Sendable, Identifiable {
        /// The chat's run key: `person:<id>` or `agent:<bot id>`.
        public var id: String
        public var name: String
        public var isPerson: Bool
        /// Other keys the same person writes under (the owner's copy names them by id and by key).
        public var aliases: [String]

        public init(id: String, name: String, isPerson: Bool, aliases: [String] = []) {
            self.id = id
            self.name = name
            self.isPerson = isPerson
            self.aliases = aliases
        }
    }

    /// The people an invited person can @: the room's members but themselves. A host before member keys names them by
    /// name; an id or an address is never a name (`PersonName.usable`).
    public static func people(of room: HostContract.MyRoom) -> [Choice] {
        (room.members ?? []).filter { !$0.you }.compactMap { member in
            guard let name = PersonName.usable(member.name, id: member.key) ?? (member.owner ? PersonName.usable(room.ownerName) : nil) else { return nil }
            let id = member.owner ? PersonSky.ownerSeed : member.key ?? member.name
            return Choice(id: "person:" + id, name: name, isPerson: true)
        }
    }

    /// The people the owner can @: everyone in the group now who isn't paused. `name` is what the app knows them as.
    public static func people(stays: [RoomStay], list: [HostPerson], name: (String) -> String?) -> [Choice] {
        stays.filter { $0.leftGen == nil }.compactMap { stay in
            let row = list.first { $0.personId == stay.person }
            guard row?.revoked != true, let name = name(stay.person) else { return nil }
            return Choice(id: "person:" + stay.person, name: name, isPerson: true, aliases: row?.key.map { ["person:" + $0] } ?? [])
        }
    }

    /// Whoever wrote last first, then those who haven't written: people before agents, each in the members' order. A
    /// person with no name isn't listed. `written` is the chat's authors, oldest first.
    public static func ordered(people: [Choice], agents: [Choice], written: [String]) -> [Choice] {
        var last: [String: Int] = [:]
        for (i, author) in written.enumerated() { last[author] = i }
        let all = people.filter { Mentions.isName($0.name) } + agents
        let at = all.map { c in ([c.id] + c.aliases).compactMap { last[$0] }.max() ?? -1 }
        return all.indices.sorted { at[$0] != at[$1] ? at[$0] > at[$1] : $0 < $1 }.map { all[$0] }
    }

    /// The full-width sign a Chinese input method types opens the list too; a pick replaces it.
    public static func isSign(_ c: Character) -> Bool { c == "@" || c == "\u{FF20}" }

    /// The `@partial` at the end of what is typed, nil while the list is closed. Chinese runs straight on into an @, so
    /// only a Latin letter, a digit, "_" or "." before it (an address) keeps it closed. The Mac and web follow the same
    /// cases (apps/desktop/src/shared/mention-cases.json).
    public static func query(_ draft: String) -> String? {
        guard let at = draft.lastIndex(where: isSign) else { return nil }
        if at > draft.startIndex {
            let before = draft[draft.index(before: at)]
            if before.isASCII, before.isLetter || before.isNumber || before == "_" || before == "." { return nil }
        }
        let query = draft[draft.index(after: at)...]
        return query.contains(where: \.isNewline) || query.count > 24 ? nil : String(query)
    }

    /// A query with Chinese in it matches anywhere in the name (a given name has no space before it); any other by the
    /// start of any part. Case and accents are ignored; there is no simplified/traditional or pinyin matching.
    public static func matches(_ name: String, query: String) -> Bool {
        if query.isEmpty { return true }
        func fold(_ s: String) -> String { s.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil) }
        let folded = fold(name), wanted = fold(query)
        if query.unicodeScalars.contains(where: \.properties.isIdeographic) { return folded.contains(wanted) }
        var at = folded.startIndex
        while at < folded.endIndex {
            if folded[at...].hasPrefix(wanted) { return true }
            guard let gap = folded[at...].firstIndex(where: { $0 == " " || $0 == "-" }) else { break }
            at = folded.index(after: gap)
        }
        return false
    }

    public static func filtered(_ choices: [Choice], query: String) -> [Choice] {
        // A name just picked and followed by a space is done, not a search for a longer one.
        if query.last?.isWhitespace == true, choices.contains(where: { query.dropLast() == $0.name[...] }) { return [] }
        return choices.filter { matches($0.name, query: query) }
    }

    /// The host's ways to @ an agent (serve/host/src/chat/group.rs `handles`): its full name, the name without spaces,
    /// or its first word, lowercased.
    static func handles(_ agent: String) -> [String] {
        let lower = agent.trimmingCharacters(in: .whitespaces).lowercased()
        let words = lower.split(whereSeparator: \.isWhitespace)
        return [lower, words.joined(), words.first.map(String.init) ?? ""].filter { !$0.isEmpty }
    }

    /// Whether the host would wake one of these agents for `text` (`group.rs` `mentions`): "@handle" not followed by
    /// more of a Latin word.
    public static func wakes(_ text: String, agents: [String]) -> Bool {
        let lower = text.lowercased()
        return agents.flatMap(handles).contains { handle in
            var from = lower.startIndex
            while let found = lower.range(of: "@" + handle, range: from ..< lower.endIndex) {
                let next = lower[found.upperBound...].unicodeScalars.first
                if next.map({ !($0.isASCII && (CharacterSet.alphanumerics.contains($0) || $0 == "_")) }) != false { return true }
                from = lower.index(after: found.lowerBound)
            }
            return false
        }
    }

    /// What picking a choice types. A person whose "@Name" would wake an agent goes in by name alone.
    public static func insertion(_ choice: Choice, agents: [String]) -> String {
        let typed = "@" + choice.name + " "
        return choice.isPerson && wakes(typed, agents: agents) ? choice.name + " " : typed
    }
}
