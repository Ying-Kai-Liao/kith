import Accessibility
import KithKit
import SwiftUI

/// Bars or a line, ink only, no grid. At accessibility sizes it draws as facts (label, value); VoiceOver gets an
/// `AXChartDescriptor`. y is a whole number: `BlockFormat.number` makes the text.
struct ChartBlockView: View {
    let chart: Blocks.ChartBlock
    @Environment(\.dynamicTypeSize) private var typeSize

    private var heading: String? {
        let names = chart.series.compactMap { $0.name }.filter { !$0.isEmpty }
        return names.isEmpty ? nil : names.joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let heading { Text(heading).font(.caption).foregroundStyle(Palette.muted) }
            if typeSize.isAccessibilitySize {
                FactsGroupView(items: asFacts).accessibilityLabel(Text(chart.alt))
            } else if chart.kind == .bars {
                bars.accessibilityChartDescriptor(BlockChartDescriptor(chart: chart))
            } else {
                line.accessibilityChartDescriptor(BlockChartDescriptor(chart: chart))
            }
        }
    }

    private var asFacts: [Blocks.Fact] {
        guard let first = chart.series.first else { return [] }
        return first.points.enumerated().map { i, point in
            var value = BlockFormat.number(point.y, in: chart)
            if chart.series.count > 1, chart.series[1].points.indices.contains(i) {
                value += " · " + BlockFormat.number(chart.series[1].points[i].y, in: chart)
            }
            return Blocks.Fact(label: point.x, value: value)
        }
    }

    private var bars: some View {
        let points = chart.series.first?.points ?? []
        let top = max(1, points.map(\.y).max() ?? 1)
        return VStack(alignment: .leading, spacing: BlockMetrics.barRowGap) {
            ForEach(Array(points.enumerated()), id: \.offset) { _, point in
                HStack(spacing: BlockMetrics.barGap) {
                    Text(point.x).font(.footnote).foregroundStyle(Palette.muted).lineLimit(1)
                        .frame(width: BlockMetrics.barLabelColumn, alignment: .leading)
                    GeometryReader { geo in
                        ZStack(alignment: .leading) {
                            RoundedRectangle(cornerRadius: BlockMetrics.barRadius, style: .continuous).fill(Palette.panel)
                            RoundedRectangle(cornerRadius: BlockMetrics.barRadius, style: .continuous).fill(Palette.ink)
                                .frame(width: geo.size.width * CGFloat(max(0, point.y)) / CGFloat(top))
                        }
                    }
                    .frame(height: BlockMetrics.barHeight)
                    Text(BlockFormat.number(point.y, in: chart)).font(.footnote.weight(.medium)).monospacedDigit()
                        .foregroundStyle(Palette.ink).lineLimit(1)
                        .frame(minWidth: BlockMetrics.barValueColumn, alignment: .trailing)
                }
            }
        }
    }

    private var line: some View {
        let all = chart.series.flatMap { $0.points.map(\.y) }
        let labels = chart.series.first?.points.map(\.x) ?? []
        return VStack(spacing: 4) {
            ZStack {
                Rectangle().fill(Palette.line).frame(height: 1).frame(maxHeight: .infinity, alignment: .bottom)
                ForEach(Array(chart.series.enumerated()), id: \.offset) { i, series in
                    ChartLineShape(values: series.points.map(\.y), lo: all.min() ?? 0, hi: all.max() ?? 1)
                        .stroke(i == 0 ? Palette.ink : Palette.muted,
                                style: StrokeStyle(lineWidth: BlockMetrics.lineWidth, lineCap: .round, lineJoin: .round, dash: i == 0 ? [] : [4, 3]))
                }
            }
            .frame(height: BlockMetrics.lineHeight)
            HStack {
                Text(labels.first ?? "")
                Spacer()
                Text(labels.last ?? "")
            }
            .font(.caption2).foregroundStyle(Palette.tertiary).lineLimit(1)
        }
    }
}

private struct ChartLineShape: Shape {
    let values: [Int64]
    let lo: Int64
    let hi: Int64

    func path(in rect: CGRect) -> Path {
        var path = Path()
        guard values.count > 1 else { return path }
        // Double math only: an Int64 difference could overflow for a block no validator has capped.
        let span = max(1, Double(hi) - Double(lo))
        // An inset keeps the 2 pt stroke inside the frame at the top and bottom.
        let inset = BlockMetrics.lineWidth
        for (i, v) in values.enumerated() {
            let point = CGPoint(x: rect.minX + rect.width * Double(i) / Double(values.count - 1),
                                y: rect.maxY - inset - (rect.height - 2 * inset) * (Double(v) - Double(lo)) / span)
            if i == 0 { path.move(to: point) } else { path.addLine(to: point) }
        }
        return path
    }
}

/// What VoiceOver reads for a chart: the alt as title and summary, and the points as data a person can step through.
struct BlockChartDescriptor: AXChartDescriptorRepresentable {
    let chart: Blocks.ChartBlock

    func makeChartDescriptor() -> AXChartDescriptor {
        let categories = chart.series.first?.points.map(\.x) ?? []
        let ys = chart.series.flatMap { $0.points.map { Double($0.y) } }
        let lo = min(0, ys.min() ?? 0)
        let hi = max(lo + 1, ys.max() ?? 1)
        let x = AXCategoricalDataAxisDescriptor(title: "", categoryOrder: categories)
        let y = AXNumericDataAxisDescriptor(title: "", range: lo ... hi, gridlinePositions: []) { value in
            BlockFormat.number(Int64(clamping: Int(max(-9.2e18, min(9.2e18, value.rounded())))), in: chart)
        }
        let series = chart.series.enumerated().map { i, s in
            AXDataSeriesDescriptor(name: s.name ?? "Series \(i + 1)", isContinuous: chart.kind == .line,
                                   dataPoints: s.points.map { AXDataPoint(x: $0.x, y: Double($0.y)) })
        }
        return AXChartDescriptor(title: chart.alt, summary: chart.alt, xAxis: x, yAxis: y, additionalAxes: [], series: series)
    }
}
