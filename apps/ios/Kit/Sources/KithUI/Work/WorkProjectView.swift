import KithKit
import SwiftUI

/// One project's page (the prototype's PROJ): its groups by state, then how many older items there are.
struct WorkProjectView: View {
    let projectId: String
    let sources: [WorkSource]
    let onOpen: (ComputerID, String, String?) -> Void

    var body: some View {
        let page = WorkBoard.project(projectId, sources.map(\.snapshot))
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(page.groups) { group in
                    Text(group.title)
                        .kithText(.label).fontWeight(.semibold).foregroundStyle(Palette.muted)
                        .padding(.horizontal, KithSpacing.gutter).padding(.top, 16).padding(.bottom, 4)
                        .accessibilityAddTraits(.isHeader)
                    ForEach(group.entries) { entry in
                        if let source = sources.first(where: { $0.id == entry.computerId }) {
                            WorkRow(entry: entry, source: source, showsHost: sources.count > 1,
                                    finishedDate: group.kind == .doneThisWeek || group.kind == .doneThisMonth, onOpen: onOpen)
                        }
                    }
                }
                if page.earlier > 0 {
                    Text("Earlier · \(page.earlier)")
                        .kithText(.label).fontWeight(.semibold).foregroundStyle(Palette.muted)
                        .padding(.horizontal, KithSpacing.gutter).padding(.top, 16).padding(.bottom, 4)
                        .accessibilityAddTraits(.isHeader)
                }
            }
            .padding(.bottom, 24)
        }
        .refreshable {
            let owned = sources.map(\.work)
            await withTaskGroup(of: Void.self) { group in
                for store in owned { group.addTask { await store.load() } }
            }
        }
        .background(SkyBackground(.home))
        .navigationTitle(page.name)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
    }
}
