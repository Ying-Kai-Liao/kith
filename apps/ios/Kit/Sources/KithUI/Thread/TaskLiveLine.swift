import KithKit
import SwiftUI

/// Over the box while a task works: who is working and what they are doing, and Stop. A task is plain messages in the
/// chat (no card), so this line is where its run shows and ends.
struct TaskLiveLine: View {
    let bot: Bot?
    /// Other working tasks besides the one this Stop ends.
    var more = 0
    var stopping = false
    let stop: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            LiveDot(tint: AgentTint.resolve(bot?.avatarColor))
            Text(bot.map { "\($0.name) is working" } ?? "Working").fontWeight(.semibold).foregroundStyle(Palette.ink).lineLimit(1)
            if let activity = bot?.activity, !activity.isEmpty {
                Text("· \(activity)").foregroundStyle(Palette.muted).lineLimit(1)
            }
            Spacer(minLength: 4)
            if more > 0 { Text("+\(more)").foregroundStyle(Palette.muted) }
            Button(action: stop) {
                HStack(spacing: 4) {
                    Image(systemName: "stop.fill").font(.system(size: 9))
                    Text("Stop").fontWeight(.semibold)
                }
                .foregroundStyle(Palette.ink)
                .padding(.horizontal, 10)
                .frame(minHeight: 30)
                .overlay(Capsule().strokeBorder(Palette.line, lineWidth: 1))
                .contentShape(Capsule())
            }
            .buttonStyle(PressScale())
            .disabled(stopping)
            .opacity(stopping ? 0.5 : 1)
            .accessibilityLabel("Stop this task")
        }
        .kithText(.secondary)
        .padding(.leading, 12)
        .padding(.trailing, 6)
        .frame(minHeight: 40)
        .background(Palette.panel, in: Capsule())
        .accessibilityElement(children: .contain)
    }
}
