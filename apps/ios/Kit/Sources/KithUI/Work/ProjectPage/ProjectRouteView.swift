import KithKit
import Observation
import SwiftUI

/// What a project page has read from the computers: one `projectPage` answer per computer, and whether the first round
/// is still out. A fresh model per project (the route is `.id(projectId)`), so a project never shows another's page.
@MainActor
@Observable
final class ProjectRouteModel {
    private(set) var reads: [ComputerID: WorkStore.PageRead] = [:]
    /// No computer has answered yet.
    private(set) var loading = true

    /// Reads the page from every computer at once: on opening, on pull to refresh and on "Couldn't refresh".
    func load(_ projectId: String, sources: [WorkSource]) async {
        let tasks = sources.map { source in (id: source.id, task: Task { await source.work.loadPage(projectId) }) }
        for (id, task) in tasks { reads[id] = await task.value }
        loading = false
    }

    /// The name of the computer that could not be read, when every read failed (none answered, none is from before pages).
    func unreachable(_ sources: [WorkSource]) -> String? {
        guard !loading, !reads.isEmpty else { return nil }
        let failed = sources.filter { if case .failed? = reads[$0.id] { true } else { false } }
        return failed.count == sources.count ? failed.first?.hostName : nil
    }

    /// Each computer's answer in the computers' order: a fresh one, or the last held when it can't be read now (then
    /// `offline`). Before the first round a held answer stands in; a computer from before project pages says nothing.
    func answers(_ projectId: String, sources: [WorkSource]) -> [(computer: ComputerID, page: HostContract.ProjectPage?, offline: Bool)] {
        sources.map { source in
            switch reads[source.id] {
            case let .answered(page)?: (source.id, page, false)
            case let .failed(cached)?: (source.id, cached, true)
            case .unsupported?: (source.id, nil, false)
            case nil: (source.id, source.work.pages[projectId], false)
            }
        }
    }
}

/// Where a project header leads: the bound page when a computer answers one, else today's page, exactly. An old host, a
/// call that fails with nothing held, or a project nobody binds is today's page with no banner.
struct ProjectRouteView: View {
    let projectId: String
    let sources: [WorkSource]
    /// The previous page's name for Back.
    var back = "Work"
    var onOpenChat: ((_ computer: ComputerID, _ chat: String) -> Void)?
    @State private var model = ProjectRouteModel()

    var body: some View {
        let answers = model.answers(projectId, sources: sources)
        let choice = ProjectPageRules.choose(answers.map { ($0.computer, $0.page) })
        // Work already knows a bound project by its glance: the page's bar and skeleton can draw before the answer.
        let hint = sources.lazy.compactMap { $0.work.glances[projectId] }.first
        Group {
            switch choice {
            case let .bound(computer, page):
                ProjectPageView(projectId: projectId, sources: sources, page: page, computerId: computer,
                                offline: answers.first { $0.computer == computer }?.offline ?? false,
                                kindTitle: page.kind.title, refresh: refresh, back: back, onOpenChat: onOpenChat)
            case .unbound:
                if model.loading, let hint {
                    ProjectPageView(projectId: projectId, sources: sources, page: nil, computerId: nil, offline: false,
                                    kindTitle: hint.kind.title, refresh: refresh, back: back, onOpenChat: onOpenChat)
                } else if let hint, let down = model.unreachable(sources) {
                    // Work says it is bound but no computer can be read and nothing is held: keep the frame, say so.
                    ProjectPageView(projectId: projectId, sources: sources, page: nil, computerId: nil, offline: false,
                                    kindTitle: hint.kind.title, unreachable: down, refresh: refresh, back: back, onOpenChat: onOpenChat)
                } else {
                    WorkProjectView(projectId: projectId, sources: sources, back: back)
                }
            }
        }
        .animation(Motion.fade, value: choice)
        .task { await model.load(projectId, sources: sources) }
    }

    private func refresh() async {
        await withTaskGroup(of: Void.self) { group in
            for source in sources { group.addTask { await source.work.load() } }
        }
        await model.load(projectId, sources: sources)
    }
}
