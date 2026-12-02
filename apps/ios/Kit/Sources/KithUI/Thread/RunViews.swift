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

/// Where the flow goes into a topic: its title between hairlines, and the day when no time separator says it.
/// Tapping opens the topic.
struct SubjectDivider: View {
    let title: String
    let date: Date?
    let open: () -> Void

    var body: some View {
        let day = date.map { " · " + $0.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated)) } ?? ""
        Button(action: open) {
            HStack(spacing: 10) {
                Rectangle().fill(Palette.border).frame(height: 1)
                Text("\(Text(title).fontWeight(.semibold).foregroundStyle(Palette.ink))\(day)")
                    .kithText(.secondary)
                    .foregroundStyle(Palette.muted)
                    .lineLimit(1)
                    .layoutPriority(1)
                Rectangle().fill(Palette.border).frame(height: 1)
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .padding(.top, 8)
        .accessibilityLabel("Topic: \(title)")
        .accessibilityHint("Opens the topic")
    }
}
