import Foundation

/// The person behind another person's message in a group room. The host stores such a message as a user entry, so it has
/// to be told apart from one's own words and from a prompt.
public struct PostingPerson: Equatable, Sendable {
    /// Their person id, or the key the host gives members in its place; for their face. Never shown.
    public var id: String
    public var name: String
    /// The sky that came with their message.
    public var sky: Int?

    public init(id: String, name: String, sky: Int? = nil) {
        self.id = id
        self.name = name
        self.sky = sky
    }
}

public extension EntrySender {
    /// The id of the person who posted; nil for an outside bot.
    var personKey: String? { botId?.isEmpty == false ? nil : person ?? name }

    /// What a person is called (`PersonName`): the one `known` finds for them, else the one the message carries.
    func calledName(known: (String) -> String?) -> String {
        PersonName.shown(person.flatMap(known), sent: name, id: person)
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
        return PostingPerson(id: sender.personKey ?? "", name: sender.calledName(known: known), sky: sender.sky)
    }
}
