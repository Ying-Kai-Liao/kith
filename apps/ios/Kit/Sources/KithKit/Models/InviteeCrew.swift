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

    /// Whether a contact's chat is pinned. The one who invited you is pinned until you unpin them; the choice is kept,
    /// so they are never pinned again behind your back. Anyone else is pinned only when `byDefault` says so.
    public static func isPinned(contactId: String, byDefault: Bool, unpinned: Set<String>) -> Bool {
        byDefault && !unpinned.contains(contactId)
    }

    /// `unpinned` kept as a comma-separated string in the app's settings.
    public static func parse(_ stored: String) -> Set<String> { Set(stored.split(separator: ",").map(String.init)) }
    public static func store(_ ids: Set<String>) -> String { ids.sorted().joined(separator: ",") }
}
