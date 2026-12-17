import KithKit
import SwiftUI

/// What the section reads and calls on one owned computer. A store's own (`init(store:)`), or the demo's.
@MainActor
public struct FeedAskSource: Identifiable {
    public let id: ComputerID
    let hostName: String
    let feed: FeedStore
    let bots: () -> [String: Bot]
    let requests: () -> [BotGuest]
    let answering: (String) -> String?
    let deciding: (String) -> String?
    let respond: (Entry, String?) -> Void
    let decide: (BotGuest, String) -> Void
    /// This account owns the computer (an invitee's asks are only those the host lets them answer).
    let isOwner: Bool
    /// A chat's own entries, for the chat's ring when the host sends no list of asks.
    let entries: (String) -> [Entry]
    /// Sends a key (`BotStore.provideSecret`); the demo's does nothing.
    let provide: (Entry, String?, [String: String]) async throws -> Void
    /// What a Connect card calls (`BotStore.connectActions`); the demo's does nothing.
    let connect: (Entry) -> ConnectActions

    public init(id: ComputerID, hostName: String, feed: FeedStore, bots: @escaping () -> [String: Bot] = { [:] },
                requests: @escaping () -> [BotGuest] = { [] }, answering: @escaping (String) -> String? = { _ in nil },
                deciding: @escaping (String) -> String? = { _ in nil }, respond: @escaping (Entry, String?) -> Void,
                decide: @escaping (BotGuest, String) -> Void = { _, _ in }, isOwner: Bool = true,
                entries: @escaping (String) -> [Entry] = { _ in [] },
                provide: @escaping (Entry, String?, [String: String]) async throws -> Void = { _, _, _ in },
                connect: @escaping (Entry) -> ConnectActions = { _ in .inert }) {
        self.id = id
        self.hostName = hostName
        self.feed = feed
        self.bots = bots
        self.requests = requests
        self.answering = answering
        self.deciding = deciding
        self.respond = respond
        self.decide = decide
        self.isOwner = isOwner
        self.entries = entries
        self.provide = provide
        self.connect = connect
    }

    public init(store: BotStore) {
        self.init(id: store.computer.id, hostName: store.hostName, feed: store.feed, bots: { store.bots },
                  requests: { store.botGuests.requests }, answering: { store.answering[$0] },
                  deciding: { store.botGuests.deciding[$0] },
                  respond: { store.respond($0, option: $1, fromFeed: true) },
                  decide: { bot, option in Task { await store.botGuests.decide(bot, option: option) } },
                  isOwner: store.isOwner, entries: { store.allEntries($0) },
                  provide: { try await store.provideSecret($0, account: $1, values: $2) },
                  connect: store.connectActions)
    }

    var computer: FeedAskComputer {
        FeedAskComputer(id: id, hostName: hostName, bots: bots(), asks: feed.openAsks, botRequests: requests(), isOwner: isOwner)
    }

    /// One chat's view of the computer: the list's asks plus the chat's own pending ones, so a host without the list
    /// (or before it was read) still counts what the chat shows.
    func computer(chat: String) -> FeedAskComputer {
        var one = computer
        one.asks = AskQueue.merged(listed: feed.openAsks.filter { $0.botId == chat }, chatEntries: entries(chat), isOwner: isOwner)
        one.botRequests = []
        return one
    }
}

/// What waits on the person, pinned above the Feed's stories, with no header of its own: a question from an agent is a
/// post tagged "Your turn", a bot from outside asking to join a card. Permission asks are the story ring's (`AskRing`).
struct FeedAsksSection: View {
    let sources: [FeedAskSource]

    var body: some View {
        let cards = FeedAskCards.cards(computers: sources.map(\.computer)).filter { $0.botRequest != nil || $0.question != nil }
        if !cards.isEmpty {
            let showsHosts = sources.count > 1
            VStack(alignment: .leading, spacing: 0) {
                ForEach(cards) { item in
                    VStack(alignment: .leading, spacing: 6) {
                        if showsHosts { Text(item.hostName).kithText(.secondary).foregroundStyle(Palette.muted) }
                        if let source = sources.first(where: { $0.id == item.computerId }) { row(item, source) }
                    }
                    .padding(.horizontal, KithSpacing.gutter)
                    .padding(.vertical, 6)
                    .transition(.opacity)
                }
            }
            .padding(.bottom, 10)
        }
    }

    @ViewBuilder
    private func row(_ item: FeedAskCard, _ source: FeedAskSource) -> some View {
        if let question = item.question, let entry = item.entry {
            FeedQuestionPost(question: question, at: item.at, bot: source.feed.agentBot(entry.data.agent ?? ""),
                             agent: entry.data.agent ?? question.agent, answering: source.answering(entry.id)) {
                source.respond(entry, $0)
            }
        } else if let bot = item.botRequest {
            DecisionCard(item.card, tint: .neutral, answering: source.deciding(bot.botId)) { source.decide(bot, $0) }
        }
    }
}

/// An agent's question as a post of the Feed: its face, "video  5 Dec demo · 2m" on the header line, the "Your turn"
/// tag, the question, and its own answers as buttons. A second tap while one is on its way does nothing.
struct FeedQuestionPost: View {
    let question: FeedQuestion
    let at: Int64
    let bot: Bot?
    let agent: String
    let answering: String?
    let onChoose: (String) -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            FeedFace(bot: bot, agent: agent, size: 40)
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    Text(question.agent).font(KithText.secondary.font).fontWeight(.semibold).foregroundStyle(Palette.ink)
                    if let group = question.group { Text(group).font(KithText.secondary.font).foregroundStyle(Palette.ink2) }
                    Text("\u{00B7} " + RelativeTime.short(Date(timeIntervalSince1970: Double(at) / 1000)))
                        .font(KithText.secondary.font).foregroundStyle(Palette.muted)
                    Spacer(minLength: 0)
                }
                Text("Your turn").font(KithText.label.font).fontWeight(.semibold).foregroundStyle(Palette.muted)
                Text(question.title).font(KithText.body.font).foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
                if let detail = question.detail, !detail.isEmpty {
                    Text(detail).font(KithText.secondary.font).foregroundStyle(Palette.muted).fixedSize(horizontal: false, vertical: true)
                }
                QuestionAnswerButtons(options: question.options, answering: answering, onChoose: onChoose)
            }
        }
        .accessibilityElement(children: .contain)
    }
}

/// An agent's own answers to its question as buttons: the first filled, the rest quiet. A second tap while one is on its
/// way does nothing.
struct QuestionAnswerButtons: View {
    let options: [DecisionOption]
    let answering: String?
    /// The fill of the quiet answers: the card's own surface needs a darker one than a post on the page.
    var quiet: Color = Palette.bubbleAgent
    let onChoose: (String) -> Void

    var body: some View {
        HStack(spacing: 8) {
            ForEach(options) { option in
                Button { onChoose(option.id) } label: {
                    HStack(spacing: 6) {
                        Text(option.title).font(KithText.secondary.font).fontWeight(.semibold)
                        if answering == option.id { ProgressView().controlSize(.mini) }
                    }
                    .foregroundStyle(option.role == .primary ? Palette.background : Palette.ink)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 44)
                    .background(option.role == .primary ? Palette.ink : quiet, in: Capsule())
                }
                .buttonStyle(.plain)
                .opacity(answering == nil || answering == option.id ? 1 : 0.4)
            }
        }
        .disabled(answering != nil)
        .padding(.top, 2)
    }
}
