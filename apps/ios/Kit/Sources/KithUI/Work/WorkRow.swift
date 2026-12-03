import KithKit
import SwiftUI

/// What the Work screens read and call on one owned computer.
@MainActor
public struct WorkSource: Identifiable {
    public let id: ComputerID
    let hostName: String
    let work: WorkStore
    let bots: () -> [String: Bot]
    /// The computer's store: its rooms open on it. Nil for the demo, which has no rooms to open.
    let store: BotStore?
    /// Topic id to the agents working in it now, for the live line.
    let live: () -> [String: [String]]
    /// The asks, when they are not the store's own (the demo's).
    let askSource: FeedAskSource?

    public init(id: ComputerID, hostName: String, work: WorkStore, bots: @escaping () -> [String: Bot] = { [:] },
                store: BotStore? = nil, live: @escaping () -> [String: [String]] = { [:] }, askSource: FeedAskSource? = nil) {
        self.id = id
        self.hostName = hostName
        self.work = work
        self.bots = bots
        self.store = store
        self.live = live
        self.askSource = askSource
    }

    public init(store: BotStore) {
        self.init(id: store.computer.id, hostName: store.hostName, work: store.work, bots: { store.bots }, store: store,
                  live: { store.liveTopics })
    }

    var snapshot: WorkSnapshot {
        WorkSnapshot(computerId: id, topics: Array(work.items.values), counts: work.counts, glances: work.glances)
    }

    /// The agent's chat bot: by bot id, else by the crew name it carries.
    func bot(_ agent: String) -> Bot? {
        let all = bots()
        return all[agent] ?? all.values.first { !$0.isGroup && $0.hqAgent == agent }
    }

    /// The asks of the computers Work reads from; the demo has no store, so none unless it brings its own.
    static func askSources(_ sources: [WorkSource]) -> [FeedAskSource] {
        sources.compactMap { $0.askSource ?? $0.store.map { FeedAskSource(store: $0) } }
    }

    /// An agent's face, no tile: its chat's picture, else the crew picture its id or name gives.
    @ViewBuilder func face(_ agent: String, size: CGFloat) -> some View {
        if let bot = bot(agent) {
            BotAvatar(bot: bot, size: size)
        } else {
            BotAvatar(portrait: CrewAvatar.asset(source: nil, id: agent, name: agent, isGroup: false), id: agent, size: size)
        }
    }

    /// "mira is working": who works on the topic now; nil when nobody does.
    func liveLine(for item: WorkTopic) -> String? {
        let names = (live()[item.id] ?? []).map { bot($0)?.name ?? $0 }
        return names.isEmpty ? nil : WorkLive.line(names)
    }
}

/// A Work row's tap: the topic's room, on the computer it lives on.
struct WorkRoomRoute: Hashable {
    var computerId: ComputerID
    var topicId: String
}

/// A row of Work in the MarketRow shape (Page style): the last agent's face, the title, one line, and the time in the
/// 60 pt trailing slot.
struct WorkRow: View {
    let entry: WorkEntry
    let source: WorkSource
    let showsHost: Bool
    /// The face starts on the page's text edge, and the pressed fill reaches 12 pt past it (the bound project page).
    var flush = false
    /// False on a project's own pages, where every row would repeat the project's name.
    var showsProject = true

    private var topic: WorkTopic { entry.topic }
    private var lastAgent: String? { topic.agents.last }
    private var time: String { WorkTime.ago(topic.updatedAt) }

    var body: some View {
        NavigationLink(value: WorkRoomRoute(computerId: entry.computerId, topicId: topic.id)) {
            HStack(spacing: 14) {
                picture.frame(width: 46, height: 46)
                VStack(alignment: .leading, spacing: 2) {
                    Text(topic.title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                    if let live = source.liveLine(for: topic) {
                        HStack(spacing: 6) {
                            LiveDot(tint: AgentTint.resolve(topic.agents.last.flatMap { source.bot($0)?.avatarColor }))
                            Text(live).lineLimit(1)
                        }
                        .font(.subheadline).foregroundStyle(Palette.secondary)
                    }
                    detail
                    if showsHost { Text(source.hostName).font(.caption).foregroundStyle(Palette.tertiary) }
                }
                Spacer(minLength: 8)
                Text(time).font(.caption).foregroundStyle(Palette.tertiary).frame(width: 60, alignment: .trailing)
            }
            .padding(.horizontal, flush ? 0 : 12)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(WorkRowPressStyle(bleed: flush ? 12 : 0))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("\(topic.title), \(source.liveLine(for: topic).map { $0 + ", " } ?? "")\(spoken), \(time)"))
        .accessibilityHint("Opens the topic")
    }

    /// A face straight on the row, no tile.
    @ViewBuilder private var picture: some View {
        if let agent = lastAgent {
            source.face(agent, size: 46)
        } else {
            RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Palette.bubbleAgent)
        }
    }

    /// "N PRs · N merged" for a PR topic, else "<project> · N messages".
    private var plainLine: String {
        if topic.kind == .pr, !topic.stops.isEmpty {
            return "\(topic.stops.count) PRs · \(topic.merged) merged"
        }
        let messages = topic.msgCount == 1 ? "1 message" : "\(topic.msgCount) messages"
        return showsProject ? [topic.project?.name ?? "No project", messages].joined(separator: " · ") : messages
    }

    private var spoken: String { topic.ask?.text ?? plainLine }

    @ViewBuilder private var detail: some View {
        if let ask = topic.ask {
            HStack(spacing: 6) {
                Circle().fill(Palette.danger).frame(width: 7, height: 7)
                Text(ask.text).lineLimit(1)
            }
            .font(.subheadline).foregroundStyle(Palette.secondary)
        } else {
            Text(plainLine).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
        }
    }
}
