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

/// A row of Work (the design's topicRow): the last agent's picture, the title, one line, and how long ago.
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
            HStack(spacing: 12) {
                picture
                VStack(alignment: .leading, spacing: 2) {
                    Text(topic.title).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink).lineLimit(1)
                    detail
                    if showsHost { Text(source.hostName).kithText(.label).foregroundStyle(Palette.faint) }
                }
                Spacer(minLength: 8)
                Text(time).kithText(.secondary).foregroundStyle(Palette.muted)
            }
            .padding(.horizontal, KithSpacing.gutter)
            .padding(.vertical, KithSpacing.rowV)
            .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(chat == nil)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("\(topic.title), \(spoken), \(time)"))
        .accessibilityHint(chat == nil ? "" : "Opens the chat")
    }

    @ViewBuilder private var picture: some View {
        let size: CGFloat = 44
        if let agent = lastAgent {
            if let bot = source.bot(agent) {
                BotAvatar(bot: bot, size: size)
            } else {
                BotAvatar(portrait: CrewAvatar.asset(source: nil, id: agent, name: agent, isGroup: false), id: agent, size: size)
            }
        } else {
            RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Palette.surface).frame(width: size, height: size)
        }
    }

    /// "<project> · N messages", with "N merged" for a PR that has landed steps.
    private var plainLine: String {
        var parts = [topic.project?.name ?? "No project", topic.msgCount == 1 ? "1 message" : "\(topic.msgCount) messages"]
        if topic.kind == .pr, topic.merged > 0 { parts.append("\(topic.merged) merged") }
        return parts.joined(separator: " · ")
    }

    private var spoken: String { topic.ask?.text ?? plainLine }

    @ViewBuilder private var detail: some View {
        if let ask = topic.ask {
            HStack(spacing: 6) {
                Circle().fill(Palette.danger).frame(width: 7, height: 7)
                Text(ask.text).lineLimit(1)
            }
            .kithText(.secondary).foregroundStyle(Palette.ink2)
        } else {
            Text(plainLine).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(1)
        }
    }
}
