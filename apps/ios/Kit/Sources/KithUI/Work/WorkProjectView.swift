import KithKit
import SwiftUI

/// One project's page (the design's SCR.p, in the Page style): a search, then Your turn, Last 3 days and Earlier,
/// twelve rows at a time.
struct WorkProjectView: View {
    let projectId: String
    let sources: [WorkSource]
    @State private var search = ""
    @State private var limit = WorkBoard.pageSize

    var body: some View {
        let full = WorkBoard.project(projectId, sources.map(\.snapshot), query: search)
        let page = full.limited(limit)
        WorkPageScroll {
            WorkSearchField(prompt: "Search topics", text: $search)
                .onChange(of: search) { limit = WorkBoard.pageSize }
            ForEach(page.groups) { group in
                WorkTitledSection(title: group.title) {
                    WorkItemGrid {
                        ForEach(group.entries) { entry in
                            if let source = sources.first(where: { $0.id == entry.computerId }) {
                                WorkRow(entry: entry, source: source, showsHost: sources.count > 1, showsProject: projectId.isEmpty)
                            }
                        }
                    }
                }
            }
            if page.groups.isEmpty, !search.isEmpty {
                Text("No topics match “\(search)”.").font(.subheadline).foregroundStyle(Palette.secondary)
            }
            if full.shown > page.shown {
                Button("Load more topics") {
                    withAnimation(Motion.fade) { limit += WorkBoard.pageSize }
                }
                .buttonStyle(SecondaryButtonStyle())
                .frame(maxWidth: .infinity)
            }
        }
        .refreshable {
            let owned = sources.map(\.work)
            await withTaskGroup(of: Void.self) { group in
                for store in owned { group.addTask { await store.load() } }
            }
        }
        .background {
            ZStack(alignment: .top) {
                Palette.background.ignoresSafeArea()
                SkyBackground(.header)
            }
        }
        .navigationTitle(page.name)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 1) {
                    Text(page.name).font(.headline).foregroundStyle(Palette.text).lineLimit(1)
                    Text(page.total == 1 ? "1 topic" : "\(page.total) topics")
                        .font(.caption).foregroundStyle(Palette.muted)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .toolbar(.visible, for: .navigationBar)
    }
}
