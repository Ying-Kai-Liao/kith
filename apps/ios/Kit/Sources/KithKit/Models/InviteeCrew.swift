import Foundation

/// What an invited person's Crew and You pages say about the one who invited them. Pure; the screens pass the names in.
public enum InviteeCrew {
    /// The owner's display name: the name a group room carries, else the inviter's contact name, else the computer's name.
    public static func owner(roomOwner: String?, inviter: String?, computerName: String) -> String {
        ownerName(roomOwner: roomOwner, inviter: inviter) ?? computerName
    }

    /// The owner's name when something carries it; nil otherwise. For text that must not call a person by their
    /// computer's name ("Studio Mac's keys and browsers").
    public static func ownerName(roomOwner: String?, inviter: String?) -> String? {
        for candidate in [roomOwner, inviter] {
            let name = candidate?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            if !name.isEmpty { return name }
        }
        return nil
    }

    /// "Kai's"; a name ending in s takes only the apostrophe ("James'").
    public static func possessive(_ owner: String) -> String { owner.hasSuffix("s") ? "\(owner)'" : "\(owner)'s" }

    /// The line under a shared agent's name. `role` is nil for a host that sent no role per agent: then only "From Kai".
    public static func subtitle(owner: String, role: InviteRole?) -> String {
        switch role {
        case .member: "From \(owner) · can work"
        case .guest: "From \(owner) · can ask"
        default: "From \(owner)"
        }
    }

    /// The end of the list for a person who owns no computer.
    public static func hint(owner: String, sharedAgents: Int) -> String {
        sharedAgents > 0 ? "Agents \(owner) shared with you · you have none of your own yet" : "\(owner) hasn't shared an agent with you yet"
    }

    /// Under her name on the You page.
    public static func kithLine(owner: String) -> String { "In \(possessive(owner)) Kith" }

    /// The People chip: someone with no computer has no people store, but the one who invited them is a person in Crew.
    public static func showsPeopleChip(ownsComputer: Bool, peopleAvailable: Bool, hasInviterChat: Bool) -> Bool {
        (ownsComputer && peopleAvailable) || hasInviterChat
    }

    /// The one who invited you starts pinned only when you own no computer: then they are your way into Kith, while
    /// an owner has agents and rooms of their own to keep on top.
    public static func pinnedByDefault(invitedMe: Bool, ownsComputer: Bool) -> Bool { invitedMe && !ownsComputer }

    /// Whether a contact's chat is pinned. What you chose wins over `byDefault` and is kept, so an unpinned chat is
    /// never pinned again behind your back.
    public static func isPinned(contactId: String, byDefault: Bool, pinned: Set<String>, unpinned: Set<String>) -> Bool {
        pinned.contains(contactId) || (byDefault && !unpinned.contains(contactId))
    }

    /// Records a Pin or Unpin, leaving the id in exactly one of the two sets.
    public static func setPinned(_ on: Bool, contactId: String, pinned: inout Set<String>, unpinned: inout Set<String>) {
        if on {
            pinned.insert(contactId)
            unpinned.remove(contactId)
        } else {
            unpinned.insert(contactId)
            pinned.remove(contactId)
        }
    }

    /// The pinned and unpinned ids, each kept as a comma-separated string in the app's settings.
    public static func parse(_ stored: String) -> Set<String> { Set(stored.split(separator: ",").map(String.init)) }
    public static func store(_ ids: Set<String>) -> String { ids.sorted().joined(separator: ",") }
}
