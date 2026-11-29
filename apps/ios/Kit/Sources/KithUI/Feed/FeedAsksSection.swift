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
    let agentColor: (String) -> String?

    public init(id: ComputerID, hostName: String, feed: FeedStore, bots: @escaping () -> [String: Bot] = { [:] },
                requests: @escaping () -> [BotGuest] = { [] }, answering: @escaping (String) -> String? = { _ in nil },
                deciding: @escaping (String) -> String? = { _ in nil }, respond: @escaping (Entry, String?) -> Void,
                decide: @escaping (BotGuest, String) -> Void = { _, _ in }, agentColor: @escaping (String) -> String? = { _ in nil }) {
        self.id = id
        self.hostName = hostName
        self.feed = feed
        self.bots = bots
        self.requests = requests
        self.answering = answering
        self.deciding = deciding
        self.respond = respond
        self.decide = decide
        self.agentColor = agentColor
    }

    public init(store: BotStore) {
        self.init(id: store.computer.id, hostName: store.hostName, feed: store.feed, bots: { store.bots },
                  requests: { store.botGuests.requests }, answering: { store.answering[$0] },
                  deciding: { store.botGuests.deciding[$0] },
                  respond: { store.respond($0, option: $1, fromFeed: true) },
                  decide: { bot, option in Task { await store.botGuests.decide(bot, option: option) } },
                  agentColor: { store.agentBot($0)?.avatarColor })
    }

    var computer: FeedAskComputer {
        FeedAskComputer(id: id, hostName: hostName, bots: bots(), asks: feed.openAsks, botRequests: requests())
    }
}

/// "Your turn": what waits on the owner, pinned above the Feed's stories. One card per ask of every owned computer,
/// answered in place with the chat's own call, so the chat and Crew clear when the entry's event comes back.
struct FeedAsksSection: View {
    let sources: [FeedAskSource]
    /// A key row opens the card where it is: the computer, the chat, the entry.
    let onOpen: (ComputerID, String, String?) -> Void

    var body: some View {
        let cards = FeedAskCards.cards(computers: sources.map(\.computer))
        if !cards.isEmpty {
            let showsHosts = sources.count > 1
            VStack(alignment: .leading, spacing: 0) {
                Text("YOUR TURN · \(cards.count)")
                    .kithText(.label).fontWeight(.semibold)
                    .foregroundStyle(Palette.muted)
                    .padding(.horizontal, KithSpacing.gutter)
                    .padding(.bottom, 4)
                    .accessibilityLabel("Your turn, \(cards.count)")
                    .accessibilityAddTraits(.isHeader)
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
        if let bot = item.botRequest {
            DecisionCard(item.card, answering: source.deciding(bot.botId)) { source.decide(bot, $0) }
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
                .background(AgentTint.resolve(item.color).b.opacity(0.32), in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Opens the chat")
        } else if let entry = item.entry, let limit = entry.data.limit {
            // An agent at its limit with a run waiting, or a person at theirs: answered here, in its pair.
            LimitCardView(entry: entry,
                          tint: AgentTint.resolve(item.color.isEmpty ? source.agentColor(limit.agent) : item.color),
                          answering: source.answering(entry.id), board: true) {
                source.respond(entry, $0)
            }
        } else if let entry = item.entry {
            // The same pending state as the chat's card: a second tap while one is on its way does nothing.
            VStack(alignment: .leading, spacing: 0) {
                DecisionCard(item.inline, tint: AgentTint.resolve(item.color), answering: source.answering(entry.id)) {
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
