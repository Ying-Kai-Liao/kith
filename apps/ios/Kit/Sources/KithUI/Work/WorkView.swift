import KithKit
import SwiftUI

/// The computers an owner also joined, for the Work that shows both.
public struct JoinedWork {
    let stores: [BotStore]
    let owner: (BotStore) -> String
    let onOpen: (_ store: BotStore, _ source: HostContract.MemberWorkOpen, _ lastLineId: String?) -> Void

    public init(stores: [BotStore], owner: @escaping (BotStore) -> String,
                onOpen: @escaping (_ store: BotStore, _ source: HostContract.MemberWorkOpen, _ lastLineId: String?) -> Void) {
        self.stores = stores
        self.owner = owner
        self.onOpen = onOpen
    }
}

/// Where a header tap goes: the project's page ("" is "Not in a project").
public struct WorkProjectRoute: Hashable {
    public var projectId: String
    public init(projectId: String) { self.projectId = projectId }
}

/// Work: every topic, grouped by project, across every computer you own. A row opens the topic's room; back comes
/// back here.
public struct WorkView: View {
    let sources: [WorkSource]
    @State private var askSheet: AskSheetRequest?

    /// Opens an agent's chat (the project page's menu and links); nil where the screen has no chats to open.
    let onOpenChat: ((_ computer: ComputerID, _ chat: String) -> Void)?

    /// Computers she joined (not owns), when she has both: their topics follow her own Work, a section per owner.
    let joined: JoinedWork?

    /// The asks of the computers Work reads from; the demo has no store, so no strip.
    private var askSources: [FeedAskSource] { WorkSource.askSources(sources) }

    public init(sources: [WorkSource], joined: JoinedWork? = nil, onOpenChat: ((_ computer: ComputerID, _ chat: String) -> Void)? = nil) {
        self.sources = sources
        self.joined = joined
        self.onOpenChat = onOpenChat
    }

    public init(stores: [BotStore], joined: JoinedWork? = nil, onOpenChat: ((_ computer: ComputerID, _ chat: String) -> Void)? = nil) {
        self.init(sources: stores.map { WorkSource(store: $0) }, joined: joined, onOpenChat: onOpenChat)
    }

    public var body: some View {
        content
            .task { await load() }
            .askSheet($askSheet, sources: askSources)
            .navigationDestination(for: WorkProjectRoute.self) { route in
                ProjectRouteView(projectId: route.projectId, sources: sources, onOpenChat: onOpenChat).id(route.projectId)
            }
            .navigationDestination(for: WorkRoomRoute.self) { route in
                if let store = sources.first(where: { $0.id == route.computerId })?.store {
                    RoomScreen(store: store, topicId: route.topicId)
                }
            }
    }

    private func load() async {
        let owned = sources.map(\.work)
        let feeds = sources.compactMap(\.store).map(\.feed)
        await withTaskGroup(of: Void.self) { group in
            for store in owned { group.addTask { await store.load() } }
            for feed in feeds { group.addTask { await feed.loadAsks() } }
        }
        if let joined { await MemberWorkView.load(joined.stores) }
    }

    private var phases: [WorkStore.Phase] { sources.map(\.work.phase) }

    @ViewBuilder private var content: some View {
        if sources.isEmpty {
            note("Connect a computer to see Work.", systemImage: "wifi.slash")
        } else if phases.allSatisfy({ $0 == .needsUpdate }) {
            note("Work shows here once your Mac's Kith is updated.", systemImage: "arrow.down.circle")
        } else if !phases.contains(.ready), phases.contains(where: { $0 == .idle || $0 == .loading }) {
            WorkPageScroll { WorkSkeleton() }
        } else if !phases.contains(.ready), case .offline(let why)? = phases.first(where: { if case .offline = $0 { true } else { false } }) {
            note(why, systemImage: "wifi.slash")
        } else {
            list
        }
    }

    private var list: some View {
        let snapshots = sources.map(\.snapshot)
        let sections = WorkBoard.home(snapshots)
        let notShown = WorkBoard.notShown(snapshots)
        let asks = AskQueue.cards(computers: askSources.map(\.computer))
        let face = FeedAskSource.face(of: asks, in: askSources)
        return WorkPageScroll {
            AskStrip(cards: asks, face: face.bot, faceName: face.name) { askSheet = AskSheetRequest() }
            if sections.isEmpty { note("No topics yet.", systemImage: "checkmark.circle").frame(minHeight: 280) }
            ForEach(sections) { section in
                VStack(alignment: .leading, spacing: 12) {
                    WorkProjectLink(projectId: section.projectId, name: section.name, total: section.total, kind: section.kind?.title)
                    if !section.glance.isEmpty { WorkGlance(blocks: section.glance) }
                    WorkItemGrid {
                        ForEach(section.shownEntries) { entry in
                            if let source = sources.first(where: { $0.id == entry.computerId }) {
                                WorkRow(entry: entry, source: source, showsHost: sources.count > 1)
                            }
                        }
                    }
                }
            }
            if let joined {
                MemberWorkSectionsView(sections: MemberWorkSectionsView.build(joined.stores, owner: joined.owner), stores: joined.stores, onOpen: joined.onOpen)
            }
            if let notShown {
                Text("Not shown: \(notShown.smallChats) small chats")
                    .font(.footnote).foregroundStyle(Palette.tertiary)
            }
        }
        .refreshable { await load() }
    }

    private func note(_ text: String, systemImage: String) -> some View {
        VStack(spacing: 10) {
            Image(systemName: systemImage).font(.system(size: 28)).foregroundStyle(Palette.faint)
            Text(text).font(KithText.body.font).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// A section's header row: the project name at the left, "N topics ›" at the right, or the page kind's word ("Release ›")
/// for a bound project. The whole row, 44 pt tall and full width, opens the project's page.
struct WorkProjectLink: View {
    let projectId: String
    let name: String
    let total: Int
    var kind: String?

    var body: some View {
        NavigationLink(value: WorkProjectRoute(projectId: projectId)) {
            HStack(alignment: .center, spacing: 8) {
                Text(name).font(.headline).foregroundStyle(Palette.text).padding(.leading, 4)
                Spacer(minLength: 8)
                Text(kind ?? (total == 1 ? "1 topic" : "\(total) topics"))
                Image(systemName: "chevron.right").font(.caption.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
            }
            .font(.subheadline).foregroundStyle(Palette.secondary)
            .frame(maxWidth: .infinity, minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(kind.map { "\(name), \($0), project" } ?? "\(name), \(total) topics, project"))
        .accessibilityAddTraits(.isButton)
    }
}

/// A bound project's glance under its name: the few blocks its page kind keeps for Work, 10 apart, on the title's edge
/// (rows keep their 12). No state marks here; the page shows those.
struct WorkGlance: View {
    let blocks: [Blocks.Block]

    var body: some View {
        VStack(alignment: .leading, spacing: BlockMetrics.blockSpacing) {
            ForEach(blocks) { block in BlockView(block: block, place: .glance) }
        }
        .padding(.horizontal, 4)
        // 8 to the first row, not the stack's 12.
        .padding(.bottom, -4)
    }
}
