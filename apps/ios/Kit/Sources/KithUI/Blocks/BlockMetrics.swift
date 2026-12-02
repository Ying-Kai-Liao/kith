import KithKit
import SwiftUI

/// The literal values of docs/design/DESIGN.md "Renderer tokens", so no block view types a number twice. Fonts are
/// not here: every block uses a text style, so Dynamic Type works (the style names are in each view).
public enum BlockMetrics {
    // Frame
    public static let blockSpacing: CGFloat = 10
    public static let sourceFace: CGFloat = 16

    // rows
    public static let rowMinHeight: CGFloat = 46
    public static let rowPaddingV: CGFloat = KithSpacing.rowV
    public static let leadSize: CGFloat = 28
    public static let leadGap: CGFloat = 12
    public static let leadTileRadius: CGFloat = 8
    public static let leadSymbol: CGFloat = 15
    public static let timeColumnMin: CGFloat = 52
    public static let rowTextGap: CGFloat = 2

    // facts
    public static let factsRowMin: CGFloat = 38
    public static let factsPadding: CGFloat = 10
    public static let factsLabelMin: CGFloat = 52
    public static let factsGap: CGFloat = 12
    public static let factsRadius: CGFloat = 12
    public static let ringWidth: CGFloat = 1

    // metric
    public static let metricGap: CGFloat = 8
    public static let metricPaddingV: CGFloat = 10
    public static let metricPaddingH: CGFloat = 11
    public static let metricRadius: CGFloat = 14
    public static let sparkHeight: CGFloat = 18
    public static let sparkWidth: CGFloat = 2

    // chart
    public static let barLabelColumn: CGFloat = 72
    public static let barValueColumn: CGFloat = 44
    public static let barGap: CGFloat = 8
    public static let barRowGap: CGFloat = 7
    public static let barHeight: CGFloat = 8
    public static let barRadius: CGFloat = 4
    public static let lineHeight: CGFloat = 160
    public static let lineWidth: CGFloat = 2

    // image
    public static let imageRadius: CGFloat = 14
    public static let playDisc: CGFloat = 40
    public static let durationInset: CGFloat = 8
    public static let durationRadius: CGFloat = 6
    public static let captionGap: CGFloat = 6

    // choice and form (the tinted surface is `KithRadius.card`, as DecisionCard)
    public static let surfacePadding: CGFloat = 14
    public static let surfaceFace: CGFloat = 22
    public static let optionGap: CGFloat = 6
    public static let optionMin: CGFloat = 44
    public static let optionPaddingH: CGFloat = 13
    public static let optionRadius: CGFloat = 12
    public static let pickedBorder: CGFloat = 1.5
    public static let formRowMin: CGFloat = 42
    public static let formLabelColumn: CGFloat = 52
    public static let buttonHeight: CGFloat = 40
    public static let buttonGap: CGFloat = 8
    public static let buttonsAbove: CGFloat = 10
    public static let tintStrength: Double = 0.32

    // progress
    public static let progressBar: CGFloat = 4
    public static let progressGap: CGFloat = 6

    // link
    public static let chipRadius: CGFloat = 9
    public static let chipPaddingV: CGFloat = 5
    public static let chipPaddingH: CGFloat = 9
    public static let chipSymbol: CGFloat = 13
    public static let linkRowPaddingV: CGFloat = 8
    public static let linkRowPaddingH: CGFloat = 10
    public static let linkThumb: CGFloat = 40
    public static let linkArrow: CGFloat = 11

    // Folded pill, waiting dot, tap target
    public static let pillPaddingV: CGFloat = 6
    public static let pillPaddingH: CGFloat = 11
    public static let waitingDot: CGFloat = 7
    public static let tapTarget: CGFloat = 44
}
