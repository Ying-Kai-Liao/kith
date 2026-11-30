import KithKit
import SwiftUI

/// How the folds of the chat move: the spring that opens and closes them, shared with the list's height animation.
enum FoldMotion {
    static let spring = Animation.spring(duration: 0.42, bounce: 0.12)

    /// How far the chat scales while the fingers pinch (proto `liveScale`): slight, 0.92 to 1.08.
    static func liveScale(_ pinch: CGFloat) -> CGFloat { min(max(1 + (pinch - 1) * 0.45, 0.92), 1.08) }
}

/// A run someone else prompted, folded to one line: "[face] Worked with coder · 6 replies · Trip planning ⌄".
/// Tapping opens it in place.
struct OthersRunLine: View {
    let line: RunLine
    /// The face on the line (the last bot that replied); nil: none.
    let bot: Bot?
    let expanded: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 8) {
                if line.live {
                    Spinner(size: 14)
                } else if let bot {
                    CharacterAvatar(bot: bot, size: 20, animated: false)
                }
                Text("\(Text(line.headline).fontWeight(.semibold).foregroundStyle(Palette.ink))\(line.detail)")
                    .kithText(.secondary)
                    .foregroundStyle(Palette.muted)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 0)
                Image(systemName: "chevron.down")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(Palette.muted)
                    .rotationEffect(.degrees(expanded ? 180 : 0))
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 44)
            .background(Palette.panel, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(line.accessibilityLabel)
        .accessibilityValue(expanded ? "Opened" : "Folded")
        .accessibilityHint(expanded ? "Hides these messages" : "Opens these messages")
    }
}

/// What someone else asked, inside an opened run: one line, who in bold and then the words (v52 `mline`).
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
