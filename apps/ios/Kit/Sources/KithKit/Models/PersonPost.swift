import Foundation

/// The person behind another person's message in a group room. The host stores such a message as a user entry, so it has
/// to be told apart from one's own words and from a prompt.
public struct PostingPerson: Equatable, Sendable {
    /// Their person id, for their face. Never shown.
    public var id: String
    public var name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

public extension EntrySender {
    /// The id of the person who posted; nil for an outside bot.
    var personKey: String? { botId?.isEmpty == false ? nil : person ?? name }

    /// What a person is called: the name the message carries, else the one the room's people list has for them. The host
    /// falls back to the person id as the name, and an id is never shown.
    func calledName(known: (String) -> String?) -> String {
        func usable(_ text: String?) -> String? {
            guard let text = text?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty, text != person else { return nil }
            return text
        }
        return usable(name) ?? person.flatMap { usable(known($0)) } ?? "A guest"
    }
}

public extension Entry {
    /// Who posted this, when it is another person's message; nil for one's own words, an outside bot's post and every
    /// prompt (also a person's asked from a person chat, which has no sender).
    /// `invitee`: this account is a person in somebody else's room. The host then gives a message's `clientNonce` to its
    /// sender alone, and the owner's messages carry no sender.
    func postingPerson(invitee: Bool, owner: String, known: (String) -> String?) -> PostingPerson? {
        guard kind == "user", !isRoomBotPost, !invitee || data.clientNonce == nil else { return nil }
        guard let sender = data.sender else { return invitee ? PostingPerson(id: "owner", name: owner) : nil }
        return PostingPerson(id: sender.personKey ?? "", name: sender.calledName(known: known))
    }
}
