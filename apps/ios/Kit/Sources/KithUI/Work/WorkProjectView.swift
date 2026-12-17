import KithKit
import SwiftUI

/// One project's topics (the design's SCR.p) on the inner-page shell: a search, then the topics grouped by state (Your
/// turn, Last 3 days, Earlier), twelve rows at a time with "More topics" under the last.
struct WorkProjectView: View {
    let projectId: String
    let sources: [WorkSource]
    /// The previous page's name for Back.
    var back = "Work"
    @State private var search = ""
    @State private var limit = WorkBoard.pageSize

    init(projectId: String, sources: [WorkSource], back: String = "Work") {
        self.projectId = projectId
        self.sources = sources
        self.back = back
        #if DEBUG
        // `-kithDemoScreens work-project-search`: the page with a query typed in.
        if DemoScreens.name == "work-project-search" { _search = State(initialValue: "tide") }
        #endif
    }

    var body: some View {
        let full = WorkBoard.project(projectId, sources.map(\.snapshot), query: search)
        let page = full.limited(limit)
        InnerPage(page.name, back: back) {
            EmptyView()
        } context: {
            PageContextLine(page.total == 1 ? "1 topic" : "\(page.total) topics")
        } content: {
            WorkSearchField(prompt: "Search topics", text: $search)
                .onChange(of: search) { limit = WorkBoard.pageSize }
            ForEach(page.groups) { group in
                WorkTitledSection(title: group.title, inset: 0) {
                    WorkItemGrid {
                        ForEach(group.entries) { entry in
                            if let source = sources.first(where: { $0.id == entry.computerId }) {
                                WorkRow(entry: entry, source: source, showsHost: sources.count > 1, flush: true, showsProject: projectId.isEmpty)
                            }
                        }
                    }
                }
            }
            if page.groups.isEmpty, !search.isEmpty {
                PageEmptyLine("No topics match \u{201C}\(search)\u{201D}.")
                    .padding(.leading, -4)
            }
            if full.shown > page.shown {
                PageSeeAll(label: "More topics") {
                    withAnimation(Motion.fade) { limit += WorkBoard.pageSize }
                }
                .frame(minHeight: 44)
                .padding(.top, -8)
            }
        }
        .refreshable {
            let owned = sources.map(\.work)
            await withTaskGroup(of: Void.self) { group in
                for store in owned { group.addTask { await store.load() } }
            }
        }
    }
}
