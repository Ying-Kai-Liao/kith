import Foundation

// An invited person asks the owner to let someone into a group (host `chat/room_invite.rs`, designer pp_pages.py K['jvadd'] and
// kith:designer 12-04). Her side: the + sheet's row, the name sheet, the note in the room. Kai's side: the card's words and
// buttons, and what his answer does (share the link, or nothing). Pure: the views draw it, the tests hold the rules.

/// `data.roomInvite` of the owner's card: who asked, for whom, and what the new person would get.
public struct RoomInviteCard: Codable, Hashable, Sendable {
    public var room: String?
    public var name: String?
    public var contact: String?
    /// The person the owner already knows by this name (seated at once, no link); nil for a new one.
    public var known: String?
    /// The room agents the new person would reach.
    public var agents: [String]?
}

/// What the owner's answer to the card returns: `createInvite`'s own reply for a new person (the link is a password: it goes to
/// the share sheet and nowhere else), `seated` for a known one, `closed` when the card was answered or ended already.
public struct RoomInviteAnswer: Decodable, Sendable {
    public var link: String?
    public var inviteId: String?
    public var expiresAt: Int64?
    public var personId: String?
    public var name: String?
    public var seated: Bool?
    public var closed: Bool?
}

/// What the app does with an answer.
public enum RoomInviteOutcome: Equatable, Sendable {
    /// A new person: share this invite (never stored, shown once).
    case share(CreatedInvite, name: String)
    /// The owner knew them: seated, no link.
    case seated(name: String)
    /// Answered before (another device, a double tap) or ended: no second share sheet.
    case alreadyAnswered
    /// "Not now", or an answer with nothing to share.
    case done
}

public enum RoomInviteLogic {
    public static let toolKind = "roomInvite"
    public static let allow = "allow"
    public static let notNow = "notnow"

    // MARK: her side

    /// "Invite someone" is offered only to someone who holds at least one of the room's agents: the host refuses anyone else.
    public static func canInvite(agents: [GroupAgent]) -> Bool { agents.contains(where: \.isMine) }

    public static func rowSubtitle(owner: String) -> String { "\(owner) says yes first" }

    /// The name sheet's Send is on once the name has text.
    public static func canSend(name: String) -> Bool { !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    public static func footer(owner: String, name: String) -> String {
        let who = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return "\(owner) decides. If it's a yes, \(owner) sends \(who.isEmpty ? "the invite" : "\(who) the invite")."
    }

    /// The words of a refusal. A host before `proposeRoomInvite` names no such method; the host's own words stay as they are
    /// (blank or long name, five open, not seated, no agent).
    public static func refusal(_ error: Error, owner: String) -> String {
        if isUnknownMethod(error) { return "\(InviteeCrew.possessive(owner)) computer needs an update before you can invite someone." }
        return error.localizedDescription
    }

    public static func key(_ name: String) -> String { name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }

    // MARK: the pointer in the room

    public static func isInvitePointer(_ pointer: Entry) -> Bool {
        MemberGroupLogic.isPointer(pointer) && pointer.data.kind == toolKind
    }

    /// "You asked Kai to let Ben in · waiting on Kai", for the one who asked (`mine`: the names she proposed in this room); the
    /// others in the room read "Jasmine asked Kai to let Ben in". Closed: "Kai answered · invite for Ben" (the host's line in the
    /// room says what the answer was).
    public static func note(for pointer: Entry, owner: String, mine: Set<String>, entries: [Entry] = [], me: String? = nil) -> GroupNote? {
        guard isInvitePointer(pointer) else { return nil }
        let invitee = pointer.data.invitee ?? PersonName.nobody
        let who = pointer.data.ownerName.flatMap { $0.isEmpty ? nil : $0 } ?? owner
        let shown = PersonName.shown(pointer.data.invitee)
        // `mine` is what she proposed in this launch; her own name in the room (`members`' `you`) tells hers across launches.
        let own = mine.contains(key(invitee)) || (me != nil && pointer.data.proposer == me)
        if pointer.data.state == "closed" {
            // The host's own line ("Kai let Ben in." / "Kai said not now to inviting Ben.") says what the answer was: then the
            // pointer has nothing to add. Without one, only what the data says (not whether it was yes or no).
            if entries.contains(where: { isOutcomeLine($0) && $0.seq > pointer.seq && ($0.data.text ?? "").contains(invitee) }) { return nil }
            let whose = own ? "your" : "\(PersonName.shown(pointer.data.proposer))'s"
            return GroupNote(kind: .answered, lead: "\(who) answered \(whose) invite for \(shown)", waiting: nil)
        }
        let asker = own ? "You" : PersonName.shown(pointer.data.proposer)
        return GroupNote(kind: .invite, lead: "\(asker) asked \(who) to let \(shown) in", waiting: "waiting on \(who)")
    }

    /// The line the host adds to the room when the owner answers (`room_invite.rs say`): an agent entry that did not answer,
    /// with no author. Drawn as a centred note, never as a bubble, and without "Send again".
    public static func outcomeText(_ entry: Entry) -> String {
        var text = entry.data.text ?? ""
        if text.hasSuffix(".") { text.removeLast() }
        return text
    }

    public static func isOutcomeLine(_ entry: Entry) -> Bool {
        entry.kind == "agent" && entry.data.unanswered == true && entry.data.author == ""
    }

    // MARK: his side

    /// The pointer under the owner's own card: he is the one it waits on ("waiting on you"); closed, he answered it.
    /// While the card for the same person still waits in the room the card says it all, so an open pointer has no note then.
    public static func ownerNote(for pointer: Entry, entries: [Entry] = []) -> GroupNote? {
        guard isInvitePointer(pointer) else { return nil }
        let invitee = pointer.data.invitee ?? PersonName.nobody
        if pointer.data.state != "closed", entries.contains(where: { isCard($0) && $0.data.status == "pending" && key($0.data.roomInvite?.name ?? "") == key(invitee) }) { return nil }
        let shown = PersonName.shown(pointer.data.invitee)
        if pointer.data.state == "closed" { return GroupNote(kind: .answered, lead: "You answered \u{00B7} invite for \(shown)", waiting: nil) }
        return GroupNote(kind: .invite, lead: "\(PersonName.shown(pointer.data.proposer)) wants to invite \(shown)", waiting: "waiting on you")
    }

    public static func isCard(_ entry: Entry) -> Bool {
        entry.kind == "permission" && entry.data.roomInvite != nil
    }

    /// "Jasmine asks you to let Ben in" (designer 12-04); the host's own title when it lacks the names.
    public static func title(_ entry: Entry) -> String {
        guard let name = entry.data.roomInvite?.name, !name.isEmpty, let who = entry.data.personName, !who.isEmpty else {
            return entry.data.title ?? "\(PersonName.nobody) asks you to let a person in"
        }
        return "\(PersonName.shown(who)) asks you to let \(PersonName.shown(name)) in"
    }

    /// The card's own words: what the new person gets, as the host wrote them; her contact on a second line when the text
    /// doesn't carry it.
    public static func detail(_ entry: Entry) -> String {
        let text = entry.data.detail ?? ""
        var lines = text.isEmpty ? [] : [text]
        if let contact = entry.data.roomInvite?.contact, !contact.isEmpty, !text.contains(contact) {
            lines.append("\(contact) (from \(PersonName.shown(entry.data.personName)))")
        }
        return lines.joined(separator: "\n")
    }

    /// What an answered or closed card says in place of its buttons; nil while it still waits. The host's own words close a card
    /// it ended ("They left the room.", "Who this name means changed: ask again.").
    public static func resultLine(_ entry: Entry) -> String? {
        guard let name = entry.data.roomInvite?.name, entry.data.status != "pending" else { return nil }
        if entry.data.status == "answered" {
            if entry.data.selected == allow { return entry.data.roomInvite?.known == nil ? "You let \(name) in" : "\(name) is in the room" }
            return "Not now \u{00B7} \(name)"
        }
        return entry.data.outcome ?? "Closed \u{00B7} \(name)"
    }

    /// "Let Ben in" for the allow, the host's own words for anything else ("Not now").
    public static func buttonTitle(_ option: PermissionOption, name: String?) -> String {
        guard option.optionId == allow, let name, !name.isEmpty else { return option.name }
        return "Let \(name) in"
    }

    /// What to do with the owner's answer to the card.
    public static func outcome(of answer: RoomInviteAnswer, name: String) -> RoomInviteOutcome {
        if answer.closed == true { return .alreadyAnswered }
        let shown = answer.name ?? name
        if answer.seated == true { return .seated(name: shown) }
        if let link = answer.link, !link.isEmpty, let id = answer.inviteId {
            return .share(CreatedInvite(inviteId: id, link: link, expiresAt: answer.expiresAt ?? 0, personId: answer.personId), name: shown)
        }
        return .done
    }
}
