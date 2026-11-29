import KithKit
import SwiftUI

/// What the Work screens read and call on one owned computer.
@MainActor
public struct WorkSource: Identifiable {
    public let id: ComputerID
    let hostName: String
    let work: WorkStore
    let bots: () -> [String: Bot]

    public init(id: ComputerID, hostName: String, work: WorkStore, bots: @escaping () -> [String: Bot] = { [:] }) {
        self.id = id
        self.hostName = hostName
        self.work = work
        self.bots = bots
    }

    public init(store: BotStore) {
        self.init(id: store.computer.id, hostName: store.hostName, work: store.work, bots: { store.bots })
    }

    var snapshot: WorkSnapshot {
        WorkSnapshot(computerId: id, topics: Array(work.items.values), counts: work.counts)
    }

    /// The agent's chat bot: by bot id, else by the crew name it carries.
    func bot(_ agent: String) -> Bot? {
        let all = bots()
        return all[agent] ?? all.values.first { !$0.isGroup && $0.hqAgent == agent }
    }

    /// What a tap opens: the ask's chat, else the last agent's.
    func chat(for item: WorkTopic) -> String? {
        if let ask = item.ask { return ask.chat }
        return item.agents.last.flatMap { bot($0)?.id }
    }
}

/// A row of Work in the MarketRow shape (Page style): the last agent's face, the title, one line, and the time in the
/// 60 pt trailing slot.
struct WorkRow: View {
    let entry: WorkEntry
    let source: WorkSource
    let showsHost: Bool
    let onOpen: (ComputerID, String, String?) -> Void

    private var topic: WorkTopic { entry.topic }
    private var chat: String? { source.chat(for: topic) }
    private var lastAgent: String? { topic.agents.last }
    private var time: String { WorkTime.ago(topic.updatedAt) }

    var body: some View {
        Button {
            if let chat { onOpen(entry.computerId, chat, topic.ask?.entryId) }
        } label: {
            HStack(spacing: 14) {
                picture.frame(width: 46, height: 46)
                VStack(alignment: .leading, spacing: 2) {
                    Text(topic.title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                    detail
                    if showsHost { Text(source.hostName).font(.caption).foregroundStyle(Palette.tertiary) }
                }
                Spacer(minLength: 8)
                Text(time).font(.caption).foregroundStyle(Palette.tertiary).frame(width: 60, alignment: .trailing)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(WorkRowPressStyle())
        .disabled(chat == nil)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("\(topic.title), \(spoken), \(time)"))
        .accessibilityHint(chat == nil ? "" : "Opens the chat")
    }

    /// A face straight on the row, no tile.
    @ViewBuilder private var picture: some View {
        if let agent = lastAgent {
            if let bot = source.bot(agent) {
                BotAvatar(bot: bot, size: 46)
            } else {
                BotAvatar(portrait: CrewAvatar.asset(source: nil, id: agent, name: agent, isGroup: false), id: agent, size: 46)
            }
        } else {
            RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Palette.bubbleAgent)
        }
    }

    /// "N PRs · N merged" for a PR topic, else "<project> · N messages".
    private var plainLine: String {
        if topic.kind == .pr, !topic.stops.isEmpty {
            return "\(topic.stops.count) PRs · \(topic.merged) merged"
        }
        return [topic.project?.name ?? "No project", topic.msgCount == 1 ? "1 message" : "\(topic.msgCount) messages"]
            .joined(separator: " · ")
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
