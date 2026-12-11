import KithKit
import SwiftUI

/// One section of the kind: its title, "as of <time>" with the filler's face only when stale, the blocks 10 apart (or the
/// kind's empty sentence), and "Couldn't refresh" under them when the last fill failed.
struct ProjectPageSectionView: View {
    let section: HostContract.PageSection
    /// The page's filler: whose face "as of" wears.
    let filler: String?
    let source: WorkSource?
    /// The answer is a cached one: every filled section says when it was filled.
    let offline: Bool
    let context: BlockContext
    let retry: () async -> Void

    private var stale: Bool {
        ProjectPageRules.hasBlocks(section)
            && ProjectPageRules.isStale(at: section.at, freshFor: section.freshFor, now: context.now, offline: offline)
    }

    var body: some View {
        WorkTitledSection(title: section.title, inset: 0, tag: section.new == true ? "New" : nil) {
            if stale, let at = section.at { asOf(at) }
        } content: {
            VStack(alignment: .leading, spacing: 6) {
                if let words = ProjectPageRules.emptyWords(section) {
                    Text(words).font(.footnote).foregroundStyle(Palette.muted).frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    VStack(alignment: .leading, spacing: BlockMetrics.blockSpacing) {
                        ForEach(section.blocks ?? []) { block in
                            BlockView(block: block, place: .page, context: context)
                        }
                    }
                }
                if let failedAt = section.failedAt { failed(failedAt) }
            }
        }
        .accessibilityElement(children: .contain)
    }

    private func asOf(_ at: Int64) -> some View {
        HStack(spacing: 6) {
            if let filler, let source { source.face(filler, size: BlockMetrics.sourceFace).frame(width: 16, height: 16) }
            Text("as of \(ProjectPageRules.timeWord(at, now: context.now))")
        }
        .font(.caption).foregroundStyle(Palette.muted)
        .accessibilityElement(children: .combine)
    }

    private func failed(_ at: Int64) -> some View {
        Button { Task { await retry() } } label: {
            HStack(spacing: 6) {
                Image(systemName: "arrow.clockwise").font(.system(size: 13))
                Text("Couldn\u{2019}t refresh \u{00B7} \(ProjectPageRules.agoWord(at, now: context.now))")
            }
            .font(.footnote).foregroundStyle(Palette.muted)
            .frame(maxWidth: .infinity, minHeight: BlockMetrics.tapTarget, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text("Couldn\u{2019}t refresh, \(ProjectPageRules.agoWord(at, now: context.now)). Try again."))
    }
}

/// Topics, always the last section: up to six rows from every computer's Work data, drawn flush, and the count with a
/// chevron on the right that opens the full list.
struct ProjectTopicsSection: View {
    let projectId: String
    let sources: [WorkSource]
    let openAll: () -> Void

    var body: some View {
        let topics = WorkBoard.projectTopics(projectId, sources.map(\.snapshot))
        WorkTitledSection(title: "Topics", inset: 0) {
            Button(action: openAll) {
                HStack(spacing: 4) {
                    Text(ProjectPageRules.topicCount(topics.total))
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold))
                }
                .font(.subheadline).foregroundStyle(Palette.secondary)
                // 44 pt tap area that takes no layout: the title row stays its own height.
                .padding(.vertical, 12)
                .contentShape(Rectangle())
                .padding(.vertical, -12)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("\(ProjectPageRules.topicCount(topics.total)), all topics"))
        } content: {
            if topics.entries.isEmpty {
                Text("No topics yet.").font(.footnote).foregroundStyle(Palette.muted)
            } else {
                WorkItemGrid {
                    ForEach(topics.entries) { entry in
                        if let source = sources.first(where: { $0.id == entry.computerId }) {
                            WorkRow(entry: entry, source: source, showsHost: sources.count > 1, flush: true, showsProject: false)
                        }
                    }
                }
            }
        }
    }
}
