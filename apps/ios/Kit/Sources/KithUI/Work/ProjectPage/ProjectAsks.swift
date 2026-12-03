import KithKit
import SwiftUI

/// "Waiting on you" on a bound project page: this project's asks from the ask queue, drawn as the tinted `choice`
/// blocks of the Blocks design. Until a host sends page asks (P3) the queue is the only source, and never both.
enum ProjectAsks {
    /// How many asks the page shows before "N more".
    static let limit = 3

    /// One ask of the queue as a block: its words as the question, its own answers as the options.
    struct Item: Identifiable, Equatable {
        var card: FeedAskCard
        var block: Blocks.Block
        var id: String { card.id }
    }

    /// The queue's cards for this project, oldest first: the cards whose entry is the open ask of one of the project's
    /// topics. A key or account card has no answers to draw, so it stays on the Work strip.
    static func items(projectId: String, snapshots: [WorkSnapshot], cards: [FeedAskCard]) -> [Item] {
        var wanted = Set<String>()
        for snapshot in snapshots {
            for topic in snapshot.topics where topic.project?.id == projectId {
                if let ask = topic.ask { wanted.insert("\(snapshot.computerId)/\(ask.entryId)") }
            }
        }
        return cards.compactMap { card in
            guard wanted.contains(card.id), let block = block(for: card) else { return nil }
            return Item(card: card, block: block)
        }
    }

    static func block(for card: FeedAskCard) -> Blocks.Block? {
        guard card.entry != nil, !card.opensChat else { return nil }
        let options = (card.question?.options ?? card.card.options).map { Blocks.ChoiceOption(id: $0.id, label: $0.title) }
        guard !options.isEmpty else { return nil }
        let words = card.question?.title ?? card.card.question
        // The asking agent's id: the face is theirs, and the page resolves the tint from their chat.
        return Blocks.Block(id: card.id, fallback: words, agent: card.entry?.data.agent ?? card.chat,
                            body: .choice(Blocks.ChoiceBlock(ask: words, options: options)))
    }

    /// The block as the page keeps it once answered here: the pill, until the page is left.
    static func answered(_ block: Blocks.Block, picked: [String], at: Int64) -> Blocks.Block {
        var done = block
        done.answered = Blocks.Answer(picked: picked, at: at)
        return done
    }
}

/// The section: the asks, at most three, 8 apart, then one "N more" row that opens the Asks sheet.
struct WaitingOnYouSection: View {
    let items: [ProjectAsks.Item]
    let sources: [WorkSource]
    let onMore: () -> Void
    /// Asks answered here stay as their pill until the page is left, in the place they had.
    @State private var kept: [String: Blocks.Block] = [:]
    @State private var keptOrder: [String] = []

    private var shown: [(id: String, block: Blocks.Block, item: ProjectAsks.Item?)] {
        var rows = items.map { (id: $0.id, block: kept[$0.id] ?? $0.block, item: Optional($0)) }
        for id in keptOrder where !rows.contains(where: { $0.id == id }) {
            if let block = kept[id] { rows.append((id: id, block: block, item: nil)) }
        }
        return rows
    }

    var body: some View {
        let rows = shown
        if !rows.isEmpty {
            WorkTitledSection(title: "Waiting on you", inset: 0) {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(rows.prefix(ProjectAsks.limit), id: \.id) { row in
                        BlockView(block: row.block, place: .ask, context: context(for: row))
                    }
                    if rows.count > ProjectAsks.limit {
                        let more = rows.count - ProjectAsks.limit
                        Button(action: onMore) {
                            HStack(spacing: 6) {
                                Text("\(more) more")
                                Image(systemName: "chevron.right").font(.caption2.weight(.semibold))
                            }
                            .font(.footnote.weight(.medium)).foregroundStyle(Palette.muted)
                            .frame(maxWidth: .infinity, minHeight: BlockMetrics.tapTarget, alignment: .leading)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
                .animation(Motion.layout, value: kept)
            }
        }
    }

    private func context(for row: (id: String, block: Blocks.Block, item: ProjectAsks.Item?)) -> BlockContext {
        BlockContext(now: .now, onPick: { picked in
            guard let item = row.item, let entry = item.card.entry, let option = picked.first else { return }
            WorkSource.askSources(sources).first { $0.id == item.card.computerId }?.respond(entry, option)
            if kept[item.id] == nil { keptOrder.append(item.id) }
            kept[item.id] = ProjectAsks.answered(item.block, picked: [option], at: ProjectPageRules.milliseconds(.now))
        }, agentColor: { agent in
            guard let agent else { return nil }
            return sources.lazy.compactMap { $0.bot(agent)?.avatarColor }.first
        })
    }
}
