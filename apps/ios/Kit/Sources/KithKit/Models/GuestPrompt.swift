import Foundation

// What the account is on a computer, and the owner's view of a guest's permission prompt (host `agent/bot/updates.rs`).
// The data and the answer rules live here; the screens only lay them out.

/// What this account is on one computer, for labels: "Owner", or for an invited person "Member" when any agent they
/// hold is a member's, else "Guest".
public enum AccessLevel: String, Sendable {
    case owner, member, guest

    public var title: String {
        switch self {
        case .owner: "Owner"
        case .member: "Member"
        case .guest: "Guest"
        }
    }

    /// `granted` is the member hello's list; nil (not loaded yet, or an older host) is the least: guest.
    public static func of(role: ComputerRole, granted: [GrantedAgent]?) -> AccessLevel {
        guard role == .member else { return .owner }
        return granted?.contains { $0.role == .member } == true ? .member : .guest
    }

    /// The role on one agent; nil for an agent that isn't granted.
    public static func agentRole(_ agent: String?, granted: [GrantedAgent]?) -> InviteRole? {
        guard let agent else { return nil }
        return granted?.first { $0.agent == agent }?.role
    }
}

/// A pending card outside any chat this account has, waiting for its answer: a guest's (for the owner), or one in an
/// agent's card lane (`cards:<agent>`, an agent with no chat on the computer) for whoever the host names. Neither a bot
/// in the roster nor an unread chat.
public struct GuestPrompt: Identifiable, Hashable, Sendable {
    public let entry: Entry

    public init(_ entry: Entry) { self.entry = entry }

    public var id: String { entry.id }
    /// The invitee's chat or the card lane the card is in (what the push names).
    public var chatId: String { entry.botId }
    /// "<personName> · <agent>", or the agent alone for the owner's own run.
    public var who: String {
        let person = entry.askerName
        guard let agent = entry.data.agent, !agent.isEmpty else { return person ?? PersonName.nobody }
        return person.map { "\($0) · \(agent)" } ?? agent
    }

    /// Whether a chat id is an agent's card lane: never a bot, so a push naming it opens the waiting cards.
    public static func isCardLane(_ chatId: String) -> Bool { chatId.hasPrefix("cards:") }
    /// What the agent wants to do.
    public var request: String { entry.data.title ?? "" }
    /// Only what the card offered, allow first.
    public var options: [PermissionOption] {
        let rank = ["allow_once": 0, "allow_always": 1, "reject_once": 2, "reject_always": 3]
        return (entry.data.options ?? []).sorted { (rank[$0.kind] ?? 9) < (rank[$1.kind] ?? 9) }
    }

    /// The option id of an escape card's "For this task" (host `cards/access.rs` TASK).
    public static let taskOption = "task"

    /// Whether these options are an escape card's: the one that offers "For this task".
    public static func isEscape(_ options: [PermissionOption]) -> Bool { options.contains { $0.optionId == taskOption } }

    /// An escape card's reason line: the host's title ("video asks for your Music folder for Ben's reel") with the
    /// leading agent id swapped for the agent's display name ("Video asks ..."). A title that doesn't start with the id
    /// only gets its first letter capitalised.
    public static func escapeReason(title: String, agentId: String?, agentName: String?) -> String {
        guard let id = agentId, !id.isEmpty, let name = agentName, !name.isEmpty,
              title.lowercased().hasPrefix(id.lowercased() + " ") else {
            return title.prefix(1).uppercased() + title.dropFirst()
        }
        return name + title.dropFirst(id.count)
    }

    public static func label(_ option: PermissionOption) -> String {
        switch option.kind {
        case "allow_once": "Allow"
        case "allow_always": "Always allow"
        case "reject_once": "Deny"
        case "reject_always": "Never"
        default: option.name
        }
    }

    /// An edge card is labelled in the host's words, since its two allow_always ("Always for Sam", "Turn on <job>")
    /// grant different things. Any other card goes by kind.
    public static func label(_ option: PermissionOption, edge: PermissionEdge?) -> String {
        edge != nil && !option.name.isEmpty ? option.name : label(option)
    }

    /// The options of one card with the title each button shows, never two the same. Kinds that collide ("Always allow"
    /// twice, or the exit-plan card's several) go by the host's own names; options that would still read the same
    /// (older cards stored two identical allow_always) keep only the first, since the second does the same.
    public static func titled(_ options: [PermissionOption], edge: PermissionEdge?) -> [(option: PermissionOption, title: String)] {
        // An escape card's names are the host's words ("For this task", "Always for Ben", "Not now"), never "Allow".
        if isEscape(options) { return options.map { ($0, $0.name.isEmpty ? label($0) : $0.name) } }
        let base = options.map { label($0, edge: edge) }
        var seen = Set<String>()
        var out: [(option: PermissionOption, title: String)] = []
        for (i, option) in options.enumerated() {
            let clash = base.filter { $0 == base[i] }.count > 1
            let title = clash && !option.name.isEmpty ? option.name : base[i]
            if seen.insert(title).inserted { out.append((option, title)) }
        }
        return out
    }

    /// Pending cards outside this account's bots that wait for it, oldest first: on a computer it owns those for the
    /// owner, elsewhere those the host says it may answer (`canAnswer`). `known` is the account's own bots: a card in one
    /// of those is that bot's card. One whose approver changed drops out with the host's update.
    public static func pending(in entries: [String: [Entry]], known: Set<String>, isOwner: Bool) -> [GuestPrompt] {
        var waiting: [Entry] = []
        for (chat, list) in entries where !known.contains(chat) {
            waiting += list.filter {
                $0.kind == "permission" && $0.data.status == "pending" && (isOwner ? $0.data.approver == "owner" : $0.data.canAnswer == true)
            }
        }
        waiting.sort { $0.createdAt != $1.createdAt ? $0.createdAt < $1.createdAt : $0.id < $1.id }
        return waiting.map { GuestPrompt($0) }
    }

    /// A card this account can't answer shows this and no buttons. The host says which those are (`canAnswer`, the
    /// rule its guard applies); an older host doesn't, and then a card for the owner is the owner's own on the owner's
    /// device. The host's activity line ("Waiting for Kai") carries the owner's name; without it, "the owner".
    public static func waitingText(for entry: Entry, activity: String?, isOwner: Bool) -> String? {
        guard entry.kind == "permission", entry.data.status == "pending" else { return nil }
        if let can = entry.data.canAnswer {
            guard !can else { return nil }
        } else {
            guard !isOwner, entry.data.approver == "owner" else { return nil }
        }
        if let line = entry.data.waitingLine, !line.isEmpty { return line }
        if let activity, activity.hasPrefix("Waiting for ") { return activity }
        return "Waiting for the owner"
    }
}

public extension Entry {
    /// Who a card is about, by `PersonName`; nil when it names no one (the owner's own run).
    var askerName: String? {
        guard data.personName?.isEmpty == false || data.person != nil else { return nil }
        return PersonName.shown(data.personName, sent: data.person?.name, id: data.person?.id)
    }
}
