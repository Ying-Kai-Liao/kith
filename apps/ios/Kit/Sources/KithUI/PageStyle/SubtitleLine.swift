import KithKit
import SwiftUI

/// What a subtitle does when none of its variants fits the row's width.
public enum SubtitleFit {
    /// The shortest variant, cut with "…": a last resort for lines that cannot be dropped (agent page).
    case truncate
    /// No line at all: the designer's rule, a whole phrase or nothing. The title then sits centred in its row.
    case hide
}

/// A row's second line, the one mechanism behind `PageRow` and `InstalledRow`: the first of `[text] + shorter` that fits
/// one line at the width the row gives it, else what `whenNothingFits` says. The 2 pt gap to the title lives here, so a
/// row with no subtitle has a title alone.
struct SubtitleLine: View {
    let text: String
    var shorter: [String] = []
    var whenNothingFits: SubtitleFit = .truncate
    var font: Font = .subheadline
    var warning = false
    /// What `warning` paints: the amber of other pages, or `attention` where a page keeps to one amber (routines).
    var warningColor: Color = Palette.warning
    /// A paused or off item: tertiary instead of secondary.
    var dimmed = false

    var body: some View {
        let variants = ([text] + shorter).filter { !$0.isEmpty }
        if !variants.isEmpty {
            ViewThatFits(in: .horizontal) {
                ForEach(Array(variants.enumerated()), id: \.offset) { _, line in label(line).fixedSize(horizontal: true, vertical: false) }
                switch whenNothingFits {
                case .truncate: label(variants.last ?? "")
                case .hide: Color.clear.frame(width: 0, height: 0)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func label(_ line: String) -> some View {
        Text(line).font(font.monospacedDigit()).foregroundStyle(warning ? warningColor : dimmed ? Palette.tertiary : Palette.secondary).lineLimit(1).padding(.top, 2)
    }
}

extension SubtitleRule {
    /// A description as `PageRow`'s `subtitle` plus `shorter`: the designer's candidates, longest first.
    static func variants(_ description: String?) -> (text: String, shorter: [String]) {
        let lines = candidates(description)
        return (lines.first ?? "", Array(lines.dropFirst()))
    }
}
