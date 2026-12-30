import KithKit
import Foundation

/// What a share card in a person chat shows and the Open button needs (design 2026-12-06-people-share 4.1 to 4.3). One per
/// card id: the events about a card (shared, changed, stopped, opened) all land on the same line, in any order.
public struct ShareCard: Codable, Equatable, Sendable {
    /// `sc_` and 22 characters: the same for a retry of the same share.
    public var card: String
    /// True on the phones of the account that shared; false on the other account's.
    public var ownerSide: Bool
    public var agents: [HostContract.ShareEventAgent]
    public var computerId: String?
    public var inviteId: String?
    public var token: String?
    public var expiresAt: Int64?
    /// Agents `shareStopped` named: their Open is greyed out for good (a new share is a new card).
    public var stoppedAgents: [String] = []
    /// Owner side: when the other person opened it. Receiver side: when this account told the owner it opened it.
    public var openedAt: Int64?
    /// When the newest `shareChanged` was sent, so an older one arriving late can't undo a newer level.
    public var changedAt: Int64 = 0
    /// Receiver side: when this phone last asked the owner's Mac for a fresh invite.
    public var reopenAskedAt: Int64?
    /// The account that shared: the first believed event of the card fixes it, and only that account's computer can change the card.
    public var ownerUserId: String?

    public init(card: String, ownerSide: Bool, agents: [HostContract.ShareEventAgent] = [], computerId: String? = nil, inviteId: String? = nil,
                token: String? = nil, expiresAt: Int64? = nil) {
        self.card = card
        self.ownerSide = ownerSide
        self.agents = agents
        self.computerId = computerId
        self.inviteId = inviteId
        self.token = token
        self.expiresAt = expiresAt
    }

    public func isStopped(_ agent: String) -> Bool { stoppedAgents.contains(agent) }
    /// Nothing on the card can be opened any more.
    public var allStopped: Bool { !agents.isEmpty && agents.allSatisfy { isStopped($0.agent) } }

    /// The receiver's chat says their sign-in went when the owner stopped every agent on the card. A card doesn't record whether
    /// the guest had an own account (the host deletes it on every end path), so every full stop on the receiver's side shows it;
    /// stopping one agent of several leaves only the per-agent line. Derived from `stoppedAgents`, so a repeated event shows it once.
    public var showsAccountRemovedLine: Bool { !ownerSide && allStopped }

    /// The line's id in a chat: a card is one line however many events it gets.
    public var itemId: String { Self.itemId(card) }
    public static func itemId(_ card: String) -> String { "card-\(card)" }

    /// The invite a receiver can join with: the card carries one only while the person had no binding on that Mac.
    public func invite(now: Int64) -> (computerId: String, inviteId: String, token: String)? {
        guard let computerId, let inviteId, let token, !token.isEmpty else { return nil }
        if let expiresAt, expiresAt <= now { return nil }
        return (computerId, inviteId, token)
    }
}

/// Which share events a chat believes. A sharing event speaks for the owner only when the owner's account sealed it AND
/// one of the owner's computers did (never a phone: a phone can't tell the other account what the Mac shared). Opening a
/// card is the other account's own say-so.
public enum ShareCardTrust {
    /// `knownComputerId` is the computer the chat's card already names, for the events that don't carry one themselves.
    public static func believes(_ event: HostContract.ShareSystemEvent, sender: String, senderKey: String, directory: ContactDirectory?,
                                otherUserId: String?, knownComputerId: String? = nil) -> Bool {
        guard event.ofUser == sender, let card = event.card, card.hasPrefix("sc_") else { return false }
        switch event.event {
        case .agentShared, .shareChanged, .shareStopped:
            // The computer that sealed it must be the one the card names: another computer of the same account can't speak for it.
            guard let named = event.event == .agentShared ? event.computerId : (event.computerId ?? knownComputerId) else {
                return event.event != .agentShared && directory?.computers.contains { $0.userId == sender && $0.signKey == senderKey } == true
            }
            return directory?.computers.contains { $0.userId == sender && $0.signKey == senderKey && $0.computerId == named } == true
        case .shareOpened:
            return otherUserId != nil && sender == otherUserId
        case .shareReopen, .contactAdded, .unknown:
            return false
        }
    }

    /// The events a person chat draws as a card line (or folds into one).
    public static func isCardEvent(_ event: HostContract.ShareEvent) -> Bool {
        switch event {
        case .agentShared, .shareChanged, .shareStopped, .shareOpened, .shareReopen: true
        case .contactAdded, .unknown: false
        }
    }
}

/// A share that hasn't reached the owner's Mac yet: kept on disk until `shareAgent` answers, and sent again with the same
/// `requestId` so the Mac makes one card however many times it is tried (design 4.4).
public struct ShareOutboxRow: Codable, Equatable, Sendable, Identifiable {
    public struct Agent: Codable, Equatable, Sendable {
        public var agent: String
        public var name: String
        public var level: HostContract.ShareLevel
        public init(agent: String, name: String, level: HostContract.ShareLevel) { (self.agent, self.name, self.level) = (agent, name, level) }
    }

    public var requestId: String
    public var contactId: String
    public var userId: String
    public var agents: [Agent]
    public var at: Int64
    /// The Mac refused: "removed" while this account's own removal of the person stands. The row waits for Add back.
    public var refusal: String?
    /// Why the last try didn't go, as a short code: "offline", "connecting", "dropped", "noAnswer" (the call to the Mac failed) or "notOnMac" (the Mac doesn't list this person) (`waitingLine` words them). Nil before
    /// any try and when no owned Mac is on, the case the card calls waiting for the Mac. Cleared when the share is sent.
    public var reason: String?

    public var id: String { requestId }

    public init(requestId: String, contactId: String, userId: String, agents: [Agent], at: Int64, refusal: String? = nil, reason: String? = nil) {
        self.refusal = refusal
        self.reason = reason
        self.requestId = requestId
        self.contactId = contactId
        self.userId = userId
        self.agents = agents
        self.at = at
    }

    public var removedByYou: Bool { refusal == "removed" }

    /// The line under a waiting card: "Sends when your Mac is on" only while no owned Mac is on (no `reason`); a code from a
    /// newer build reads as a dropped link.
    public func waitingLine(sending: Bool) -> String {
        if sending { return "Sending…" }
        switch reason {
        case nil, "": return "Sends when your Mac is on"
        case "offline": return "Sends when you're back online"
        case "connecting": return "Connecting to your Mac…"
        case "notOnMac": return "Sends once this chat is on your Mac"
        case "noAnswer": return "Your Mac didn't answer · trying again"
        default: return "Couldn't reach your Mac · trying again"
        }
    }

    /// What goes to the host.
    public var items: [HostContract.ShareAgentItem] { agents.map { HostContract.ShareAgentItem(agent: $0.agent, level: $0.level) } }
}

/// The words of sharing, in one place so the sheets, cards and tests agree.
public enum ShareWords {
    public static func level(_ level: HostContract.ShareLevel) -> String { level == .work ? "Can work" : "Can ask" }

    public static func levelMeaning(_ level: HostContract.ShareLevel) -> String {
        level == .work ? "Does the work asked for, on your Mac." : "Answers questions. Asks you before changing anything."
    }

    /// The same, said to the other person about the owner: "Asks Kai before changing anything."
    public static func levelMeaning(_ level: HostContract.ShareLevel, owner: String) -> String {
        let who = PersonName.mention(owner)
        return level == .work ? "Does the work asked for, on \(who)'s Mac." : "Answers questions. Asks \(who) before changing anything."
    }

    /// "Signed in as ben@icloud.com", or the Apple relay's words; nil when the contact answer carried no address.
    public static func signedIn(email: String?) -> String? {
        guard let email = email?.trimmingCharacters(in: .whitespaces), !email.isEmpty else { return nil }
        if email.lowercased().hasSuffix("@privaterelay.appleid.com") { return "Signed in with Apple · email hidden" }
        return "Signed in as \(email)"
    }

    /// "Designer", "Designer and Video", "Designer, Video and Coder".
    public static func names(_ names: [String]) -> String {
        switch names.count {
        case 0: return ""
        case 1: return names[0]
        default: return names.dropLast().joined(separator: ", ") + " and " + names[names.count - 1]
        }
    }
}
