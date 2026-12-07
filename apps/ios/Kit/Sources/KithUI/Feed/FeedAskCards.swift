import Foundation
import KithKit

// The "your turn" cards of the Feed as plain values: what one computer gives (its open asks from `FeedStore`, its
// rooms, the bots from outside waiting to join) and the cards drawn from it. Nothing here is fetched or kept.
// (apps/ios/Kit/Sources/KithUI/Feed/FeedAsksSection.swift lays them out.)

/// What one owned computer gives the section, as plain values copied from its store.
public struct FeedAskComputer: Sendable {
    public var id: ComputerID
    public var hostName: String
    /// The chats of this account's own there, by id.
    public var bots: [String: Bot]
    /// The open asks (`FeedStore.openAsks`).
    public var asks: [Entry]
    /// Bots from outside waiting for this account's answer.
    public var botRequests: [BotGuest]
    /// This account owns the computer; an invitee's asks are only those the host says they can answer.
    public var isOwner: Bool

    public init(id: ComputerID, hostName: String, bots: [String: Bot], asks: [Entry], botRequests: [BotGuest] = [], isOwner: Bool = true) {
        self.id = id
        self.hostName = hostName
        self.bots = bots
        self.asks = asks
        self.botRequests = botRequests
        self.isOwner = isOwner
    }
}

/// One card of the section, answerable in place with the chat's own call (`BotStore.respond`).
public struct FeedAskCard: Identifiable, Equatable, Sendable {
    public var id: String
    public var computerId: ComputerID
    public var hostName: String
    /// The chat (or card lane) the ask is in: what a tap on a key row opens.
    public var chat: String
    /// The permission card; nil for a bot from outside asking to join.
    public var entry: Entry?
    /// The bot from outside this answers for (`BotGuestStore.decide`).
    public var botRequest: BotGuest?
    public var card: DecisionCardModel
    /// The bot's colour, for the card's tint.
    public var color: String
    public var at: Int64
    /// An agent's question with its own answers: drawn as a post tagged "Your turn", not as a permission card.
    public var question: FeedQuestion?

    /// A key or account card: the Feed only points at it (see `FeedAskCards.secretRow`).
    public var opensChat: Bool { entry?.data.isSecretCard == true }

    /// Bots from outside waiting for the owner's answer go first, then the asks, oldest first.
    fileprivate var rank: Int { botRequest == nil ? 1 : 0 }

    /// The card's answers kept inline: the allow and the no. The rest are one tap away (`more`).
    public var inline: DecisionCardModel {
        guard card.options.count > 2, entry != nil else { return card }
        var shown = card
        shown.options = FeedAskCards.inlineOptions(card.options, entry: entry)
        return shown
    }

    /// The other answers, when the card offered more than two.
    public var more: [DecisionOption] {
        let keep = Set(inline.options.map(\.id))
        return card.options.filter { !keep.contains($0.id) }
    }
}

/// An agent's question to the person (AskUserQuestion), as the Feed's post shows it: who asked, in which group, the
/// question and its own answers as buttons.
public struct FeedQuestion: Equatable, Sendable {
    public var agent: String
    /// The group the agent asked in, when it did: "video  5 Dec demo".
    public var group: String?
    public var title: String
    public var options: [DecisionOption]
    /// What the answer does, under the title (a person's proposal to let someone in: what the new person gets).
    public var detail: String?
}

public enum FeedAskCards {
    /// A question the agent put to the person, with at least two answers of its own, as the host says (`toolName`).
    /// A host that doesn't send the name, or a question without options, stays a permission card.
    public static func isQuestion(_ entry: Entry) -> Bool {
        entry.data.toolName == "AskUserQuestion" && (entry.data.options ?? []).count >= 2
    }

    /// The question's answers as the post's buttons: the first one filled, the rest quiet. Its own words, never "Not now".
    static func question(for entry: Entry, bot: Bot?, bots: [String: Bot]) -> FeedQuestion? {
        // A person's proposal to let someone into a group: Let <name> in (filled) and Not now, the host's own option ids.
        if RoomInviteLogic.isCard(entry) {
            let name = entry.data.roomInvite?.name
            let options = (entry.data.options ?? []).enumerated().map { index, option in
                DecisionOption(id: option.optionId, title: RoomInviteLogic.buttonTitle(option, name: name), role: index == 0 ? .primary : .normal)
            }
            return FeedQuestion(agent: entry.data.personName ?? "Someone", group: bot?.isGroup == true ? bot?.name : nil,
                                title: RoomInviteLogic.title(entry), options: options, detail: RoomInviteLogic.detail(entry))
        }
        guard isQuestion(entry) else { return nil }
        let agent = entry.data.agent.map { bots[$0]?.name ?? $0 } ?? bot?.name ?? "The agent"
        let options = (entry.data.options ?? []).enumerated().map { index, option in
            DecisionOption(id: option.optionId, title: option.name, role: index == 0 ? .primary : .normal)
        }
        return FeedQuestion(agent: agent, group: bot?.isGroup == true ? bot?.name : nil, title: entry.data.title ?? "", options: options)
    }

    /// A permission card waiting on this account, as the host says (`canAnswer`). From an older host, a guest's card in
    /// a chat of this account's own is the owner's to answer, not this one's.
    public static func isWaiting(_ entry: Entry) -> Bool {
        entry.kind == "permission" && entry.data.status == "pending" && (entry.data.canAnswer ?? (entry.data.approver != "owner"))
    }

    /// Questions waiting on you in one bot's chat: what its Crew row badges.
    public static func waitingCount(in entries: [Entry]) -> Int {
        entries.filter(isWaiting).count
    }

    /// The cards of every owned computer, bots from outside first, then the asks oldest first.
    public static func cards(computers: [FeedAskComputer]) -> [FeedAskCard] {
        var out: [FeedAskCard] = []
        for computer in computers {
            // Bots from outside asking to join: no chat of the owner's either.
            for request in computer.botRequests {
                out.append(FeedAskCard(id: "\(computer.id)/bot/\(request.botId)", computerId: computer.id, hostName: computer.hostName,
                                       chat: request.botId, entry: nil, botRequest: request, card: DecisionCardModel(botRequest: request, agentName: { AgentName.display($0, in: computer.bots.values) }),
                                       color: "", at: request.createdAt))
            }
            for entry in computer.asks {
                let bot = computer.bots[entry.botId]
                var card = entry.data.isSecretCard
                    ? secretRow(entry, agent: bot?.name ?? entry.data.agent ?? "The agent") : decision(for: entry)
                card.heading = heading(for: entry, bot: bot)
                out.append(FeedAskCard(id: "\(computer.id)/\(entry.id)", computerId: computer.id, hostName: computer.hostName,
                                       chat: entry.botId, entry: entry, botRequest: nil, card: card, color: bot?.avatarColor ?? "",
                                       at: entry.createdAt, question: question(for: entry, bot: bot, bots: computer.bots)))
            }
        }
        return out.sorted { $0.rank != $1.rank ? $0.rank < $1.rank : $0.at != $1.at ? $0.at < $1.at : $0.id < $1.id }
    }

    /// "<personName> · <agent>" for an invitee's chat (or "everyone in <room> · <agent>" for a room's turn), the agent
    /// alone for the owner's own.
    static func heading(for entry: Entry, bot: Bot?) -> String {
        guard let bot else { return GuestPrompt(entry).who }
        let person = [entry.data.personName, entry.data.person?.id].compactMap { $0 }.first { !$0.isEmpty }
        return person.map { "\($0) · \(bot.name)" } ?? bot.name
    }

    /// An Access or Key card on the Feed: one line that opens the chat at the card. Never an answer or a field here, so the
    /// key is only ever typed where the agent's card is. No options: the row is the whole control.
    static func secretRow(_ entry: Entry, agent: String) -> DecisionCardModel {
        let service = entry.data.secret?.service ?? "a service"
        return DecisionCardModel(question: "\(agent) needs a key for \(service)", options: [])
    }

    /// The chat's permission card as a decision card: what it wants, where, and only the answers it offered. A plain
    /// "no" reads "Not now"; a card with words of the host's own (an edge, a delegation) keeps them.
    static func decision(for entry: Entry) -> DecisionCardModel {
        // An agent at its monthly limit: "architect used its $300 for October. One run is waiting."
        if let question = Spend.question(entry) {
            var card = DecisionCardModel(guest: GuestPrompt(entry))
            card.question = question
            card.detail = nil
            return card
        }
        let headline = switch entry.data.toolKind {
        case "execute": "Wants to run a command"
        case "edit", "delete", "move": "Wants to change files"
        case "fetch": "Wants to access the web"
        case "read", "search": "Wants to read files"
        default: "Wants to use a tool"
        }
        var card = DecisionCardModel(guest: GuestPrompt(entry))
        card.question = headline
        card.detail = entry.data.title
        if entry.data.edge == nil, entry.data.delegationId == nil, entry.data.limit == nil {
            let denies = Set((entry.data.options ?? []).filter { $0.kind == "reject_once" }.map(\.optionId))
            card.options = card.options.map { option in
                denies.contains(option.id) ? DecisionOption(id: option.id, title: "Not now", role: .destructive) : option
            }
        }
        return card
    }

    /// The allow and the no of a card with more answers than two: the first allow (the one-time one first) and the first
    /// reject, in the card's order.
    static func inlineOptions(_ options: [DecisionOption], entry: Entry?) -> [DecisionOption] {
        let kinds = Dictionary((entry?.data.options ?? []).map { ($0.optionId, $0.kind) }, uniquingKeysWith: { first, _ in first })
        let allow = options.first { kinds[$0.id] == "allow_once" } ?? options.first { kinds[$0.id]?.hasPrefix("allow") == true }
        let reject = options.first { kinds[$0.id] == "reject_once" } ?? options.first { kinds[$0.id]?.hasPrefix("reject") == true }
        return options.filter { $0.id == allow?.id || $0.id == reject?.id }
    }
}
