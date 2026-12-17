import Foundation
import KithKit

// The permission asks of the story ring and its sheet as plain values: which asks qualify, in what order, per agent,
// and the words of the ring's strip and a folded card. Nothing here is fetched or kept.
// (Asks/AskRing.swift and Asks/AskSheet.swift draw them.)

/// What an ask is, as the label and icon over its card.
struct AskKind: Equatable {
    let label: String
    let symbol: String
}

enum AskQueue {
    /// A permission the sheet may show this person: pending, and one they can answer. The host's `canAnswer` wins; an
    /// invitee never gets the owner's own asks (older hosts name only the `approver`).
    static func qualifies(_ entry: Entry, isOwner: Bool) -> Bool {
        guard entry.kind == "permission", entry.data.status == "pending", entry.data.canAnswer != false else { return false }
        if isOwner { return entry.data.approver == nil || entry.data.approver == "owner" || entry.data.canAnswer == true }
        return entry.data.canAnswer == true || entry.data.approver != "owner"
    }

    /// The cards the ring counts: a permission of the asks (never a bot from outside, never an agent's own question),
    /// oldest first as `FeedAskCards.cards` orders them.
    static func cards(computers: [FeedAskComputer]) -> [FeedAskCard] {
        let own = computers.map { computer -> FeedAskComputer in
            var kept = computer
            kept.botRequests = []
            kept.asks = computer.asks.filter { qualifies($0, isOwner: computer.isOwner) && !FeedAskCards.isQuestion($0) }
            return kept
        }
        return FeedAskCards.cards(computers: own)
    }

    /// One agent's asks: what its chat's ring counts.
    static func cards(_ cards: [FeedAskCard], chat: String) -> [FeedAskCard] {
        cards.filter { $0.chat == chat }
    }

    /// Asks from the chat's own entries, for a host that sends no list (or before it did): merged under the list's, by id.
    static func merged(listed: [Entry], chatEntries: [Entry], isOwner: Bool) -> [Entry] {
        let known = Set(listed.map(\.id))
        let extra = chatEntries.filter { !known.contains($0.id) && qualifies($0, isOwner: isOwner) }
        return (listed + extra).sorted { $0.createdAt != $1.createdAt ? $0.createdAt < $1.createdAt : $0.id < $1.id }
    }

    static func kind(_ card: FeedAskCard) -> AskKind { kind(card.entry) }

    static func kind(_ entry: Entry?) -> AskKind {
        guard let entry else { return AskKind(label: "Approval", symbol: "checkmark.shield") }
        if entry.data.isConnectCard { return AskKind(label: "Connect", symbol: "link") }
        if entry.data.isSecretCard {
            return entry.data.card == "key" ? AskKind(label: "Key", symbol: "key") : AskKind(label: "Access", symbol: "person.badge.key")
        }
        if entry.data.limit != nil { return AskKind(label: "Limit", symbol: "gauge.with.dots.needle.67percent") }
        if RoomInviteLogic.isCard(entry) { return AskKind(label: "Invite", symbol: "person.badge.plus") }
        switch entry.data.toolKind {
        case "execute": return AskKind(label: "Command", symbol: "terminal")
        case "edit", "delete", "move": return AskKind(label: "Files", symbol: "doc.text")
        case "fetch": return AskKind(label: "Web", symbol: "globe")
        case "read", "search": return AskKind(label: "Read", symbol: "eye")
        default: return AskKind(label: "Approval", symbol: "checkmark.shield")
        }
    }

    /// What the ask is about in a few words: the command, the file, the service.
    static func subject(_ card: FeedAskCard) -> String {
        if let connect = card.entry?.data.connect { return connect.title }
        if let secret = card.entry?.data.secret { return secret.service.prefix(1).uppercased() + secret.service.dropFirst() }
        if let bar = card.entry?.data.barTitle, !bar.isEmpty { return bar }
        if let title = card.entry?.data.title, !title.isEmpty { return title }
        return kind(card).label
    }

    /// The Work strip: "3 asks need you".
    static func headline(_ count: Int) -> String { count == 1 ? "1 ask needs you" : "\(count) asks need you" }

    /// The strip's second line: the asks by subject, oldest first.
    static func subtitle(_ cards: [FeedAskCard]) -> String { cards.map(subject).joined(separator: " \u{00B7} ") }

    /// The one line a card folds to once answered here: "Allowed once \u{00B7} git push".
    static func outcome(_ card: FeedAskCard, option: String?) -> String {
        guard let entry = card.entry else { return "Answered" }
        let what = subject(card)
        if entry.data.isConnectCard {
            // Settled by signing in leaves no answer of ours; only Not now is a refusal.
            return option == ConnectWords.denyOption ? "Not now \u{00B7} \(what)" : "Connected \u{00B7} \(what)"
        }
        if entry.data.isSecretCard {
            if option == "saved" { return "Saved \u{00B7} \(what) key" }
            return option == "deny" ? "Not now \u{00B7} \(what)" : "Allowed \u{00B7} \(what)"
        }
        guard let option else { return closedElsewhere }
        if let name = entry.data.roomInvite?.name {
            return option == RoomInviteLogic.allow ? "Let \(name) in" : "Not now \u{00B7} \(name)"
        }
        let kind = entry.data.options?.first { $0.optionId == option }?.kind
        let lead = switch kind {
        case "allow_once": option == GuestPrompt.taskOption ? "For this task" : "Allowed once"
        case "allow_always": "Always allowed"
        case "reject_once": "Denied"
        case "reject_always": "Never allowed"
        default: card.card.options.first { $0.id == option }?.title ?? "Answered"
        }
        return "\(lead) \u{00B7} \(what)"
    }

    /// The sheet saw this ask close without our answer (another device, the clock, the run ended).
    static let closedElsewhere = "Closed elsewhere"
}
