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
        WorkSnapshot(computerId: id, items: Array(work.items.values), doneThisWeek: work.doneThisWeek, earlier: work.earlier)
    }

    /// The agent's chat bot: by bot id, else by the crew name it carries.
    func bot(_ agent: String) -> Bot? {
        let all = bots()
        return all[agent] ?? all.values.first { !$0.isGroup && $0.hqAgent == agent }
    }

    /// What a tap opens: the ask's chat, else the last agent's.
    func chat(for item: WorkItem) -> String? {
        if let ask = item.ask { return ask.chat }
        return item.agents.last.flatMap { bot($0)?.id }
    }
}

/// A row of Work (the prototype's wrow): a picture, the title, one state line, and how long ago.
struct WorkRow: View {
    let entry: WorkEntry
    let source: WorkSource
    let showsHost: Bool
    /// A project page shows a finished item's date instead of "how long ago".
    var finishedDate = false
    let onOpen: (ComputerID, String, String?) -> Void

    private var item: WorkItem { entry.item }
    private var chat: String? { source.chat(for: item) }
    private var lastAgent: String? { item.agents.last }
    private var agentName: String { lastAgent.flatMap { source.bot($0)?.name } ?? lastAgent ?? "" }

    var body: some View {
        Button {
            if let chat { onOpen(entry.computerId, chat, item.ask?.entryId) }
        } label: {
            HStack(spacing: 12) {
                picture
                VStack(alignment: .leading, spacing: 2) {
                    Text(item.title).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink).lineLimit(1)
                    stateLine
                    if showsHost { Text(source.hostName).kithText(.label).foregroundStyle(Palette.faint) }
                }
                Spacer(minLength: 8)
                if let time { Text(time).kithText(.secondary).foregroundStyle(Palette.muted) }
            }
            .padding(.horizontal, KithSpacing.gutter)
            .padding(.vertical, KithSpacing.rowV)
            .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(chat == nil)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("\(item.title), \(spoken), \(time ?? "")"))
        .accessibilityHint(chat == nil ? "" : "Opens the chat")
    }

    private var time: String? {
        if item.state.isFinished { return finishedDate ? nil : WorkTime.ago(item.doneAt ?? item.updatedAt) }
        return WorkTime.ago(item.updatedAt)
    }

    @ViewBuilder private var picture: some View {
        let size: CGFloat = 44
        if let thumb = item.thumb, let url = URL(string: thumb), url.scheme?.hasPrefix("http") == true {
            AsyncImage(url: url) { image in image.resizable().scaledToFill() } placeholder: { Palette.surface }
                .frame(width: size, height: size).clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        } else if let agent = lastAgent {
            if let bot = source.bot(agent) {
                BotAvatar(bot: bot, size: size)
            } else {
                BotAvatar(portrait: CrewAvatar.asset(source: nil, id: agent, name: agent, isGroup: false), id: agent, size: size)
            }
        } else {
            RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Palette.surface).frame(width: size, height: size)
        }
    }

    /// The text a row reads aloud and shows under the title.
    private var spoken: String {
        switch item.state {
        case .yourTurn: item.line
        case .moving: agentName.isEmpty ? item.line : "\(agentName), \(item.line)"
        case .waiting: "Waiting on \(item.waitingOn ?? item.line)"
        case .quiet: item.line
        case .done, .dropped: finishedLine
        }
    }

    private var finishedLine: String {
        let word = item.doneWord ?? (item.state == .dropped ? "Dropped" : "Done")
        return "\(word) · \(WorkTime.day(item.doneAt ?? item.updatedAt))"
    }

    @ViewBuilder private var stateLine: some View {
        switch item.state {
        case .yourTurn:
            HStack(spacing: 6) {
                Circle().fill(Palette.danger).frame(width: 7, height: 7)
                Text(item.line).lineLimit(1)
            }
            .kithText(.secondary).foregroundStyle(Palette.ink2)
        case .moving:
            HStack(spacing: 6) {
                ThinkingOrb(size: 13, color: Palette.secondary)
                Text(agentName.isEmpty ? item.line : "\(agentName) · \(item.line)").lineLimit(1)
            }
            .kithText(.secondary).foregroundStyle(Palette.secondary)
        case .waiting:
            HStack(spacing: 6) {
                Circle().strokeBorder(Palette.faint, lineWidth: 1.5).frame(width: 9, height: 9)
                Text("Waiting on \(item.waitingOn ?? item.line)").lineLimit(1)
            }
            .kithText(.secondary).foregroundStyle(Palette.muted)
        case .quiet:
            Text(item.line).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(1)
        case .done, .dropped:
            Text(finishedLine).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(1)
        }
    }
}
