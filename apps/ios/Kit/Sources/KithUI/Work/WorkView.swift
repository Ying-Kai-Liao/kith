import KithKit
import SwiftUI

/// Where a header tap goes: the project's page ("" is "Not in a project").
struct WorkProjectRoute: Hashable {
    var projectId: String
}

/// Work: your topics, grouped by project, across every computer you own. It makes no navigation of its own beyond
/// the project page: a row opens its chat through `onOpen`.
public struct WorkView: View {
    let sources: [WorkSource]
    let onOpen: (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void

    public init(sources: [WorkSource], onOpen: @escaping (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void) {
        self.sources = sources
        self.onOpen = onOpen
    }

    public init(stores: [BotStore], onOpen: @escaping (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void) {
        self.init(sources: stores.map { WorkSource(store: $0) }, onOpen: onOpen)
    }

    public var body: some View {
        content
            .task { await load() }
            .navigationDestination(for: WorkProjectRoute.self) { route in
                WorkProjectView(projectId: route.projectId, sources: sources, onOpen: onOpen)
            }
    }

    private func load() async {
        let owned = sources.map(\.work)
        await withTaskGroup(of: Void.self) { group in
            for store in owned { group.addTask { await store.load() } }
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
        return WorkPageScroll {
            if sections.isEmpty { note("No topics yet.", systemImage: "checkmark.circle").frame(minHeight: 280) }
            ForEach(sections) { section in
                WorkTitledSection(title: section.name) {
                    WorkProjectLink(projectId: section.projectId, name: section.name, total: section.total)
                } content: {
                    WorkItemGrid {
                        ForEach(section.entries) { entry in
                            if let source = sources.first(where: { $0.id == entry.computerId }) {
                                WorkRow(entry: entry, source: source, showsHost: sources.count > 1, onOpen: onOpen)
                            }
                        }
                    }
                }
            }
            if let notShown {
                Text("Not shown: \(notShown.agentRuns) agent runs without you · \(notShown.smallChats) small chats")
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

/// "N topics ›" at the right of a section title; a tap opens the project's page.
struct WorkProjectLink: View {
    let projectId: String
    let name: String
    let total: Int

    var body: some View {
        NavigationLink(value: WorkProjectRoute(projectId: projectId)) {
            HStack(spacing: 4) {
                Text(total == 1 ? "1 topic" : "\(total) topics")
                Image(systemName: "chevron.right").font(.caption.weight(.semibold))
            }
            .font(.subheadline).foregroundStyle(Palette.secondary)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text("\(name), \(total) topics, project"))
        .accessibilityAddTraits(.isButton)
    }
}
