import KithKit
import SwiftUI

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

    /// The asks of the computers Work reads from; the demo has no store, so no strip.
    private var askSources: [FeedAskSource] { sources.compactMap { $0.askSource ?? $0.store.map { FeedAskSource(store: $0) } } }

    public init(sources: [WorkSource]) {
        self.sources = sources
    }

    public init(stores: [BotStore]) {
        self.init(sources: stores.map { WorkSource(store: $0) })
    }

    public var body: some View {
        content
            .task { await load() }
            .askSheet($askSheet, sources: askSources)
            .navigationDestination(for: WorkProjectRoute.self) { route in
                WorkProjectView(projectId: route.projectId, sources: sources)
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
                    WorkProjectLink(projectId: section.projectId, name: section.name, total: section.total)
                    WorkItemGrid {
                        ForEach(section.entries) { entry in
                            if let source = sources.first(where: { $0.id == entry.computerId }) {
                                WorkRow(entry: entry, source: source, showsHost: sources.count > 1)
                            }
                        }
                    }
                }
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

/// A section's header row: the project name at the left, "N topics ›" at the right. The whole row, 44 pt tall and full
/// width, opens the project's page.
struct WorkProjectLink: View {
    let projectId: String
    let name: String
    let total: Int

    var body: some View {
        NavigationLink(value: WorkProjectRoute(projectId: projectId)) {
            HStack(alignment: .center, spacing: 8) {
                Text(name).font(.headline).foregroundStyle(Palette.text).padding(.leading, 4)
                Spacer(minLength: 8)
                Text(total == 1 ? "1 topic" : "\(total) topics")
                Image(systemName: "chevron.right").font(.caption.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
            }
            .font(.subheadline).foregroundStyle(Palette.secondary)
            .frame(maxWidth: .infinity, minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text("\(name), \(total) topics, project"))
        .accessibilityAddTraits(.isButton)
    }
}
