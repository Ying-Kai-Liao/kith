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

    public init(id: ComputerID, hostName: String, feed: FeedStore, bots: @escaping () -> [String: Bot] = { [:] },
                requests: @escaping () -> [BotGuest] = { [] }, answering: @escaping (String) -> String? = { _ in nil },
                deciding: @escaping (String) -> String? = { _ in nil }, respond: @escaping (Entry, String?) -> Void,
                decide: @escaping (BotGuest, String) -> Void = { _, _ in }) {
        self.id = id
        self.hostName = hostName
        self.feed = feed
        self.bots = bots
        self.requests = requests
        self.answering = answering
        self.deciding = deciding
        self.respond = respond
        self.decide = decide
    }

    public init(store: BotStore) {
        self.init(id: store.computer.id, hostName: store.hostName, feed: store.feed, bots: { store.bots },
                  requests: { store.botGuests.requests }, answering: { store.answering[$0] },
                  deciding: { store.botGuests.deciding[$0] },
                  respond: { store.respond($0, option: $1, fromFeed: true) },
                  decide: { bot, option in Task { await store.botGuests.decide(bot, option: option) } })
    }

    var computer: FeedAskComputer {
        FeedAskComputer(id: id, hostName: hostName, bots: bots(), asks: feed.openAsks, botRequests: requests())
    }
}

/// What waits on the person, pinned above the Feed's stories, with no header of its own: a question from an agent is a
/// post tagged "Your turn", the rest a card. One per ask of every owned computer, answered in place with the chat's
/// own call, so the chat and Crew clear when the entry's event comes back.
struct FeedAsksSection: View {
    let sources: [FeedAskSource]
    /// A key row opens the card where it is: the computer, the chat, the entry.
    let onOpen: (ComputerID, String, String?) -> Void

    var body: some View {
        let cards = FeedAskCards.cards(computers: sources.map(\.computer))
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
        } else if item.opensChat {
            // Never a field here: the key is typed on the agent's own card in the chat.
            Button { onOpen(item.computerId, item.chat, item.entry?.id) } label: {
                HStack(spacing: 10) {
                    Image(systemName: "key").foregroundStyle(Palette.muted)
                    VStack(alignment: .leading, spacing: 2) {
                        if let heading = item.card.heading { Text(heading).kithText(.label).foregroundStyle(Palette.muted) }
                        Text(item.card.question).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Palette.muted)
                }
                .padding(14)
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Opens the chat")
        } else if let entry = item.entry, let limit = entry.data.limit {
            // An agent at its limit with a run waiting, or a person at theirs: answered here, in its pair.
            LimitCardView(entry: entry,
                          tint: .neutral,
                          answering: source.answering(entry.id), board: true) {
                source.respond(entry, $0)
            }
        } else if let entry = item.entry {
            // The same pending state as the chat's card: a second tap while one is on its way does nothing.
            VStack(alignment: .leading, spacing: 0) {
                DecisionCard(item.inline, tint: .neutral, answering: source.answering(entry.id)) {
                    source.respond(entry, $0)
                }
                if !item.more.isEmpty {
                    Menu {
                        ForEach(item.more) { option in Button(option.title) { source.respond(entry, option.id) } }
                    } label: {
                        Text("More options").kithText(.secondary).foregroundStyle(Palette.muted)
                            .frame(maxWidth: .infinity, minHeight: 44)
                    }
                    .disabled(source.answering(entry.id) != nil)
                }
            }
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
