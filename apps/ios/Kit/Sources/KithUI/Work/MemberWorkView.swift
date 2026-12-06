import KithKit
import SwiftUI

/// An invited person's Work: one section per owner whose computer she joined, one row per topic she is part of
/// (`memberWork`). A row opens its source, a room or her chat with the owner, scrolled to the newest line she is shown there.
public struct MemberWorkView: View {
    let stores: [BotStore]
    /// The owner's name as the rest of the app calls them (the person chat's, else the room's, else the computer's).
    let owner: (BotStore) -> String
    let onOpen: (_ store: BotStore, _ source: HostContract.MemberWorkOpen, _ lastLineId: String?) -> Void

    public init(stores: [BotStore], owner: @escaping (BotStore) -> String,
                onOpen: @escaping (_ store: BotStore, _ source: HostContract.MemberWorkOpen, _ lastLineId: String?) -> Void) {
        self.stores = stores
        self.owner = owner
        self.onOpen = onOpen
    }

    private var sections: [MemberWorkSection] { MemberWorkSectionsView.build(stores, owner: owner) }

    public var body: some View {
        content
            .task { await load() }
    }

    private func load() async { await MemberWorkView.load(stores) }

    static func load(_ stores: [BotStore]) async {
        await withTaskGroup(of: Void.self) { group in
            for store in stores.map(\.memberWork) { group.addTask { await store.load() } }
        }
    }

    @ViewBuilder private var content: some View {
        let sections = sections
        let loading = stores.contains { $0.memberWork.phase == .idle || $0.memberWork.phase == .loading } && sections.allSatisfy { $0.rows.isEmpty }
        if stores.isEmpty {
            note("Nothing here yet", "Topics you\u{2019}re part of show up here.")
        } else if loading {
            WorkPageScroll { WorkSkeleton() }
        } else if sections.allSatisfy({ $0.rows.isEmpty && !$0.unreachable }) {
            note("Nothing here yet", "Topics you\u{2019}re part of show up here.")
                .refreshable { await load() }
        } else {
            list(sections)
        }
    }

    private func list(_ sections: [MemberWorkSection]) -> some View {
        WorkPageScroll { MemberWorkSectionsView(sections: sections, stores: stores, onOpen: onOpen) }
            .refreshable { await load() }
    }

    private func note(_ title: String, _ detail: String) -> some View {
        VStack(spacing: 6) {
            Text(title).font(.headline).foregroundStyle(Palette.text)
            Text(detail).font(KithText.body.font).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The sections and the footer, with no scroll of their own: alone on a member's Work, or under an owner's own Work.
struct MemberWorkSectionsView: View {
    let sections: [MemberWorkSection]
    let stores: [BotStore]
    let onOpen: (_ store: BotStore, _ source: HostContract.MemberWorkOpen, _ lastLineId: String?) -> Void

    /// The sections of the joined computers, for both the screen above and the owner's Work.
    static func build(_ stores: [BotStore], owner: (BotStore) -> String) -> [MemberWorkSection] {
        MemberWorkBoard.sections(stores.map { store in
            MemberWorkInput(computerId: store.computer.id, owner: owner(store), topics: store.memberWork.topics,
                            roomNames: store.myRooms.mapValues(\.name), unreachable: store.memberWork.phase == .unreachable)
        })
    }

    var body: some View {
        Group {
            ForEach(sections) { section in
                WorkTitledSection(title: section.owner) {
                    if !section.unreachable { Text(section.count).font(.subheadline).foregroundStyle(Palette.secondary) }
                } content: {
                    if section.unreachable {
                        Text("Couldn\u{2019}t reach \(section.owner)\u{2019}s computer.")
                            .font(.subheadline).foregroundStyle(Palette.secondary).padding(.horizontal, 4)
                    } else {
                        WorkItemGrid {
                            ForEach(section.rows) { row in
                                if let store = stores.first(where: { $0.computer.id == row.computerId }) {
                                    MemberWorkRowView(row: row, store: store) { onOpen(store, row.topic.open, row.topic.lastLineId) }
                                }
                            }
                        }
                    }
                }
            }
            Text(MemberWorkBoard.footer(owners: sections.map(\.owner)))
                .font(.footnote).foregroundStyle(Palette.tertiary)
                .padding(.horizontal, 4)
        }
    }
}

/// A row in the Work row's shape: the last agent's face, the title, one line (a red dot first when it is her call) and
/// the time in the 60 pt trailing slot.
struct MemberWorkRowView: View {
    let row: MemberWorkRow
    let store: BotStore
    let action: () -> Void

    private var time: String { WorkTime.ago(row.topic.updatedAt) }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                face.frame(width: 46, height: 46)
                VStack(alignment: .leading, spacing: 2) {
                    Text(row.topic.title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                    HStack(spacing: 6) {
                        if row.yourCall { Circle().fill(Palette.danger).frame(width: 7, height: 7) }
                        lineView
                    }
                    .font(.subheadline).foregroundStyle(Palette.secondary)
                }
                Spacer(minLength: 4)
                Text(time).font(.caption).foregroundStyle(Palette.tertiary).fixedSize()
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(WorkRowPressStyle(bleed: 0))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("\(row.topic.title), \(row.line), \(time)"))
        .accessibilityHint(row.topic.open.kind == "chat" ? "Opens your chat" : "Opens the group")
    }

    /// A whole phrase or nothing: the topic's line shows in full, else a tight your-call row reads "<source> · Your call".
    /// Only the plain rows, which have no tail to keep, cut the end of the line.
    @ViewBuilder private var lineView: some View {
        let p = row.parts
        if row.yourCall, !p.middle.isEmpty {
            ViewThatFits(in: .horizontal) {
                Text(p.text).lineLimit(1).fixedSize(horizontal: true, vertical: false)
                Text(p.lead + "Your call").lineLimit(1)
            }
        } else {
            Text(p.text).lineLimit(1).truncationMode(.tail)
        }
    }

    /// The agent's chat picture when she has the agent, else the crew picture its name gives.
    @ViewBuilder private var face: some View {
        if let agent = row.agent {
            if let bot = store.bots.values.first(where: { !$0.isGroup && ($0.name == agent || $0.hqAgent == agent) }) {
                BotAvatar(bot: bot, size: 46)
            } else {
                BotAvatar(portrait: CrewAvatar.asset(source: nil, id: agent, name: agent, isGroup: false), id: agent, size: 46)
            }
        } else {
            RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Palette.bubbleAgent)
        }
    }
}
