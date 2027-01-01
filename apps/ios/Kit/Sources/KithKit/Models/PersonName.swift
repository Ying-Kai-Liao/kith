import Foundation

/// The one rule for what a person is called, wherever the app names one. Look the sender up first (`myRooms`' members by
/// `key` for an invited person, `people` by `personId` for the owner), then the name the line or card carries, then
/// "A guest". Never an id, never anything with "@". The host decides the name itself (`chat/names.rs`); this also covers
/// a host from before that, which sends ids as names, and lines cached from one.
public enum PersonName {
    public static let nobody = "A guest"
    /// A contact with no name, as a title or a label. Never inside a sentence: `mention` and `sentence` are for that.
    public static let noName = "No name yet"

    /// False for the two stand-ins and for nothing at all: none of them is what somebody is called.
    public static func isName(_ name: String) -> Bool { !name.isEmpty && name != nobody && name != noName }

    /// `name` inside a sentence, a button or a confirm: "Remove this person from Trip?".
    public static func mention(_ name: String) -> String { isName(name) ? name : "this person" }

    /// `name` as a title or a label of a contact: "No name yet" for a stand-in.
    public static func title(_ name: String) -> String { isName(name) ? name : noName }

    /// The first name, for a header's row of names. A stand-in is left whole.
    public static func first(_ name: String) -> String {
        guard isName(name), name.lowercased() != "the owner", name.lowercased() != "this person" else { return name }
        return name.split(whereSeparator: \.isWhitespace).first.map(String.init) ?? name
    }

    /// `name` at the start of a sentence: "This person removed you". A real name is left as it is.
    public static func sentence(_ name: String) -> String { isName(name) && name != "this person" ? name : "This person" }

    /// `text` trimmed, or nil when it is no name: blank, anything with "@", an id the host makes (`guest-1a2b3c`, `p_...`)
    /// or `id` itself.
    public static func usable(_ text: String?, id: String? = nil) -> String? {
        guard let name = text?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty, name != id, !name.contains("@"),
              name.range(of: "^(guest-[0-9a-f]+|p_[A-Za-z0-9_-]+)$", options: .regularExpression) == nil else { return nil }
        return name
    }

    /// `looked` is the name found for the sender, `sent` the one that came with the line.
    public static func shown(_ looked: String?, sent: String? = nil, id: String? = nil) -> String {
        usable(looked, id: id) ?? usable(sent, id: id) ?? nobody
    }

    /// The name an account has of its own, by the cloud's rule (`cleanName`): first and last name, else the username, and
    /// neither when it holds an "@" in any width, since an email address is never used as a name. Nil: ask for one.
    public static func account(first: String?, last: String?, username: String?) -> String? {
        let full = [first, last].compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        return [full.joined(separator: " "), username ?? ""]
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first { !$0.isEmpty && $0.rangeOfCharacter(from: CharacterSet(charactersIn: "@\u{FE6B}\u{FF20}")) == nil }
    }

    /// One typed name as the account's two fields: split at the first space. A name with no space (a Chinese one, say)
    /// goes whole into the first name.
    public static func split(_ name: String) -> (first: String, last: String?) {
        let parts = name.split(maxSplits: 1, whereSeparator: \.isWhitespace).map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        return (parts.first ?? "", parts.count > 1 ? parts[1] : nil)
    }
}

/// The words of "What's your name?" (designer group-people, screen 6).
public enum NameStepWords {
    public static let title = "What\u{2019}s your name?"
    public static let field = "First and last name"
    public static let failed = "Couldn't save your name. Check your connection and try again."

    /// Who will see the name (and the photo): the group when it is known, else its owner, else whoever is chatted with.
    /// `photos` is true only when the cloud and the computer both keep them: no photo is promised before that.
    /// Photos show only in groups, so without a group there is none to mention.
    public static func subtitle(owner: String?, room: String?, photos: Bool) -> String {
        if let room { return "Everyone in \(room) sees \(saysPhoto(room: room, photos: photos) ? "your name and photo" : "your name")." }
        return owner.map { "\($0) sees your name." } ?? "The people you chat with see your name."
    }

    /// Whether that line promises a photo: saving under it counts as told (`SharedStore.Context.photoTold`).
    public static func saysPhoto(room: String?, photos: Bool) -> Bool { room != nil && photos }

    public static func join(room: String?) -> String { room.map { "Join \($0)" } ?? "Join" }

    public static func email(owner: String?) -> String { "\(owner ?? "The owner") also sees your email. Nobody else here does." }
}
