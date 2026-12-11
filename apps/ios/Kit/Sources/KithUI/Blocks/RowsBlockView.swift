import KithKit
import SwiftUI

/// A short list: no container, hairlines between rows, a lead, a title, a sub and a trail. A page shows the
/// contract's `shown` rows and then "See all" with the count.
struct RowsBlockView: View {
    let rows: Blocks.RowsBlock
    let place: Blocks.Place
    let context: BlockContext
    @State private var all = false
    @Environment(\.dynamicTypeSize) private var typeSize

    private var limit: Int { Blocks.places[place]?.shown["rows"] ?? rows.items.count }

    private var shown: Int { all ? rows.items.count : min(limit, rows.items.count) }

    /// The longest time lead, so every time column is as wide as it.
    private var longestTime: String {
        rows.items.compactMap { $0.lead?.kind == .time ? $0.lead?.text : nil }.max { $0.count < $1.count } ?? ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(rows.items.prefix(shown).enumerated()), id: \.offset) { index, row in
                if index > 0 { Rectangle().fill(Palette.line).frame(height: 1) }
                // In the Feed the card is narrow (the avatar column takes a quarter of it): the trail drops under the sub and
                // a title may wrap, so a news row reads whole instead of cut to a few words.
                RowItem(row: row, longestTime: longestTime, stacked: typeSize.isAccessibilitySize || place == .feed, feed: place == .feed, feedLimits: place == .feed && !typeSize.isAccessibilitySize, context: context)
            }
            if rows.items.count > limit {
                Rectangle().fill(Palette.line).frame(height: 1)
                Button {
                    withAnimation(Motion.layout) { all.toggle() }
                } label: {
                    HStack(spacing: 4) {
                        Text(all ? "Show fewer" : "See all \(rows.items.count)")
                        Image(systemName: all ? "chevron.up" : "chevron.down").font(.caption2.weight(.semibold))
                    }
                    .font(.footnote.weight(.medium)).foregroundStyle(Palette.muted)
                    .frame(maxWidth: .infinity, minHeight: BlockMetrics.tapTarget, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
    }
}

private struct RowItem: View {
    let row: Blocks.Row
    let longestTime: String
    let stacked: Bool
    /// In the Feed (not at accessibility sizes) a row is capped: title 2 lines, sub 2, the trail one caption-size source
    /// line, so a long headline can't grow the card without end.
    var feedLimits = false
    /// The Feed's source line is caption size at every text size; only the line caps lift at accessibility sizes.
    var feed = false
    let context: BlockContext

    private var target: Blocks.Target? { row.open.flatMap { $0.to == .unknown ? nil : $0 } }

    private var spoken: String { [row.title, row.sub, row.trail].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ", ") }

    var body: some View {
        if let target {
            Button { context.onOpen(target) } label: { content }
                .buttonStyle(PageRowPressStyle())
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(spoken))
                .accessibilityAddTraits(.isButton)
        } else {
            content
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(spoken))
        }
    }

    private var content: some View {
        HStack(alignment: .top, spacing: BlockMetrics.leadGap) {
            BlockLead(lead: row.lead, longestTime: longestTime, context: context)
            VStack(alignment: .leading, spacing: BlockMetrics.rowTextGap) {
                Text(row.title).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink).lineLimit(feedLimits ? 2 : stacked ? nil : 1)
                if let sub = row.sub, !sub.isEmpty {
                    Text(sub).font(.footnote).foregroundStyle(Palette.muted).lineLimit(feedLimits ? 2 : stacked ? nil : 2)
                }
                if stacked, let trail { trail.font(feed ? .caption : nil).lineLimit(feedLimits ? 1 : nil) }
            }
            if !stacked {
                Spacer(minLength: 8)
                if let trail { trail }
            }
        }
        .padding(.vertical, BlockMetrics.rowPaddingV)
        .frame(maxWidth: .infinity, minHeight: BlockMetrics.rowMinHeight, alignment: .topLeading)
        .contentShape(Rectangle())
    }

    private var trail: ToneText? {
        guard let text = row.trail, !text.isEmpty else { return nil }
        return ToneText(text: text, tone: row.tone, neutral: Palette.tertiary)
    }
}

/// A row's lead, 28 pt, top-aligned with the title. A kind or icon this version doesn't know draws no lead.
struct BlockLead: View {
    let lead: Blocks.Lead?
    let longestTime: String
    let context: BlockContext

    var body: some View {
        if let lead {
            switch lead.kind {
            case .noLead: EmptyView()
            case .icon:
                if let icon = lead.icon, let symbol = BlockIcon.symbol(icon) {
                    tile { Image(systemName: symbol).font(.system(size: BlockMetrics.leadSymbol, weight: .medium)).foregroundStyle(Palette.muted) }
                }
            case .face:
                AgentFace(agent: lead.agent, size: BlockMetrics.leadSize)
            case .logo:
                if let service = lead.service, !service.isEmpty {
                    ServiceLogo(website: nil, site: service.contains(".") ? service : nil, name: service, size: BlockMetrics.leadSize)
                }
            case .thumb:
                if let file = lead.file, let image = context.loadImage(file) {
                    image.resizable().scaledToFill()
                        .frame(width: BlockMetrics.leadSize, height: BlockMetrics.leadSize)
                        .clipShape(RoundedRectangle(cornerRadius: BlockMetrics.leadTileRadius, style: .continuous))
                } else {
                    tile { Image(systemName: "photo").font(.system(size: BlockMetrics.leadSymbol, weight: .medium)).foregroundStyle(Palette.faint) }
                }
            case .time:
                if let text = lead.text {
                    ZStack(alignment: .leading) {
                        Text(longestTime.count > text.count ? longestTime : text).hidden()
                        Text(text)
                    }
                    .kithText(.code).foregroundStyle(Palette.muted).lineLimit(1)
                    .frame(minWidth: BlockMetrics.timeColumnMin, alignment: .leading)
                }
            case .letter:
                if let text = lead.text, !text.isEmpty {
                    tile { Text(String(text.prefix(1)).uppercased()).font(.footnote.weight(.bold)).foregroundStyle(Palette.muted) }
                }
            }
        }
    }

    private func tile<C: View>(@ViewBuilder _ content: () -> C) -> some View {
        RoundedRectangle(cornerRadius: BlockMetrics.leadTileRadius, style: .continuous)
            .fill(Palette.panel)
            .frame(width: BlockMetrics.leadSize, height: BlockMetrics.leadSize)
            .overlay(content())
    }
}
