import KithKit
import SwiftUI

/// How the folds of the chat move: the spring that opens and closes them, shared with the list's height animation.
enum FoldMotion {
    static let spring = Animation.spring(duration: 0.42, bounce: 0.12)

    /// How far the chat scales while the fingers pinch (proto `liveScale`): slight, 0.92 to 1.08.
    static func liveScale(_ pinch: CGFloat) -> CGFloat { min(max(1 + (pinch - 1) * 0.45, 0.92), 1.08) }
}

/// What someone else asked, in a room: who started it in bold, then the words (v52 `mline`).
struct PromptLine: View {
    let who: String
    let text: String
    /// Lines shown; nil shows the whole message (a prompt that stands on its own in a thread).
    var lines: Int? = 2

    var body: some View {
        let flat = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        Text("\(Text(who).fontWeight(.semibold).foregroundStyle(Palette.ink)) \(flat)")
            .kithText(.secondary)
            .foregroundStyle(Palette.muted)
            .lineLimit(lines)
            .truncationMode(.tail)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(who): \(flat)")
    }
}

/// Where the flow goes into a topic (v52 `f-subj`): its title alone between hairlines; the day is the time separator's
/// job. ~16pt of air above the hairline and 8pt below it, the title capped at 190pt so both hairlines always show.
/// Tapping opens the topic.
struct SubjectDivider: View {
    let title: String
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                hairline
                CappedWidth(max: 190) {
                    Text(title)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.ink)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                .layoutPriority(1)
                hairline
            }
            // The air is the tap target too: the hit area is the whole row, so it adds no visible space of its own.
            .padding(.top, 16)
            .padding(.bottom, 8)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel("Topic: \(title)")
        .accessibilityHint("Opens the topic")
    }

    /// A title hugs its text up to 190pt (a plain `.frame(maxWidth:)` would claim all 190 and push the hairlines away).
    private struct CappedWidth: Layout {
        let max: CGFloat

        private func width(_ subviews: Subviews, _ proposal: ProposedViewSize) -> CGFloat {
            let ideal = subviews[0].sizeThatFits(.unspecified).width
            return Swift.min(ideal, max, proposal.width ?? .infinity)
        }

        func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
            subviews[0].sizeThatFits(ProposedViewSize(width: width(subviews, proposal), height: proposal.height))
        }

        func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
            subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
        }
    }

    private var hairline: some View {
        Rectangle().fill(Palette.border).frame(minWidth: 24, maxWidth: .infinity).frame(height: 1)
    }
}
