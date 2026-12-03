import KithKit
import SwiftUI

/// Label and value pairs in the Info card's group: white (night), radius 12, a 1 pt line ring, hairlines between.
/// At accessibility sizes the label sits above its value.
struct FactsGroupView: View {
    let items: [Blocks.Fact]
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Group {
            if typeSize.isAccessibilitySize { stacked } else { grid }
        }
        .padding(.horizontal, BlockMetrics.factsPadding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.background, in: RoundedRectangle(cornerRadius: BlockMetrics.factsRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: BlockMetrics.factsRadius, style: .continuous).strokeBorder(Palette.line, lineWidth: BlockMetrics.ringWidth))
    }

    private var longestLabel: String { items.map(\.label).max { $0.count < $1.count } ?? "" }

    private var grid: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(items.enumerated()), id: \.offset) { index, fact in
                if index > 0 { Rectangle().fill(Palette.line).frame(height: 1) }
                HStack(alignment: .top, spacing: BlockMetrics.factsGap) {
                    // The label column is as wide as the longest label, so the values line up.
                    if !fact.label.isEmpty {
                        ZStack(alignment: .leading) {
                            Text(longestLabel).hidden()
                            Text(fact.label)
                        }
                        .font(.footnote).foregroundStyle(Palette.muted)
                        .frame(minWidth: BlockMetrics.factsLabelMin, alignment: .leading)
                    }
                    value(fact)
                }
                .padding(.vertical, BlockMetrics.factsPadding)
                .frame(maxWidth: .infinity, minHeight: BlockMetrics.factsRowMin, alignment: .topLeading)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(spoken(fact)))
            }
        }
    }

    private var stacked: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(items.enumerated()), id: \.offset) { index, fact in
                if index > 0 { Rectangle().fill(Palette.line).frame(height: 1) }
                VStack(alignment: .leading, spacing: 2) {
                    if !fact.label.isEmpty { Text(fact.label).font(.footnote).foregroundStyle(Palette.muted) }
                    value(fact)
                }
                .padding(.vertical, BlockMetrics.factsPadding)
                .frame(maxWidth: .infinity, minHeight: BlockMetrics.factsRowMin, alignment: .leading)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(spoken(fact)))
            }
        }
    }

    private func value(_ fact: Blocks.Fact) -> some View {
        ToneText(text: fact.value, tone: fact.tone, neutral: Palette.ink)
            .font(.footnote.weight(.medium)).monospacedDigit()
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func spoken(_ fact: Blocks.Fact) -> String { fact.label.isEmpty ? fact.value : "\(fact.label), \(fact.value)" }
}

/// One to three figures in equal panel cells; at accessibility sizes one per line. The sparkline is for the eye only.
struct MetricBlockView: View {
    let metric: Blocks.MetricBlock
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Group {
            if typeSize.isAccessibilitySize {
                VStack(spacing: BlockMetrics.metricGap) { cells }
            } else {
                HStack(alignment: .top, spacing: BlockMetrics.metricGap) { cells }
            }
        }
    }

    private var cells: some View {
        ForEach(Array(metric.items.enumerated()), id: \.offset) { _, item in
            VStack(alignment: .leading, spacing: 2) {
                Text(item.label).font(.caption).foregroundStyle(Palette.muted).lineLimit(2)
                HStack(alignment: .firstTextBaseline, spacing: 3) {
                    Text(item.value).font(.title3.weight(.semibold)).monospacedDigit().foregroundStyle(Palette.ink)
                    if let unit = item.unit, !unit.isEmpty { Text(unit).font(.caption).foregroundStyle(Palette.muted) }
                }
                .lineLimit(1).minimumScaleFactor(typeSize.isAccessibilitySize ? 1 : 0.7)
                if let delta = item.delta, !delta.isEmpty {
                    ToneText(text: delta, tone: item.tone, neutral: Palette.tertiary).font(.caption2)
                }
                if let spark = item.spark, spark.count > 1 {
                    SparkShape(values: spark)
                        .stroke(Palette.ink, style: StrokeStyle(lineWidth: BlockMetrics.sparkWidth, lineCap: .round, lineJoin: .round))
                        .frame(height: BlockMetrics.sparkHeight).padding(.top, 4)
                        .accessibilityHidden(true)
                }
            }
            .padding(.vertical, BlockMetrics.metricPaddingV).padding(.horizontal, BlockMetrics.metricPaddingH)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.panel, in: RoundedRectangle(cornerRadius: BlockMetrics.metricRadius, style: .continuous))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text([item.label, item.value + (item.unit.map { " " + $0 } ?? ""), item.delta].compactMap { $0 }.joined(separator: ", ")))
        }
    }
}

/// A line through whole numbers, scaled to its own min and max.
struct SparkShape: Shape {
    let values: [Int64]

    func path(in rect: CGRect) -> Path {
        var path = Path()
        // Double math only: an Int64 difference could overflow for a block no validator has capped.
        guard values.count > 1, let lo = values.min().map(Double.init), let hi = values.max().map(Double.init) else { return path }
        let span = max(1, hi - lo)
        for (i, v) in values.enumerated() {
            let point = CGPoint(x: rect.minX + rect.width * Double(i) / Double(values.count - 1),
                                y: rect.maxY - rect.height * (Double(v) - lo) / span)
            if i == 0 { path.move(to: point) } else { path.addLine(to: point) }
        }
        return path
    }
}
