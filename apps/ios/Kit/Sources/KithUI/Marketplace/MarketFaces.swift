import KithKit
import SwiftUI

/// The agents that hold something, as overlapping faces (at most three, then "+n"). A holder with no bot here gets its initial.
struct FaceStack: View {
    let agents: [String]
    @Environment(BotStore.self) private var model
    var size: CGFloat = 28

    private static let shown = 3

    var body: some View {
        HStack(spacing: -size * 0.3) {
            ForEach(Array(agents.prefix(Self.shown).enumerated()), id: \.offset) { _, agent in
                face(agent).overlay(Circle().stroke(Palette.background, lineWidth: 2))
            }
            if agents.count > Self.shown {
                Text("+\(agents.count - Self.shown)").font(.caption2.weight(.semibold)).foregroundStyle(Palette.secondary)
                    .frame(width: size, height: size).background(Palette.bubbleAgent, in: Circle())
                    .overlay(Circle().stroke(Palette.background, lineWidth: 2))
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Held by " + agents.map(name).formatted(.list(type: .and)))
    }

    private func name(_ agent: String) -> String { model.bots.values.first { $0.hqAgent == agent }?.name ?? agent }

    @ViewBuilder private func face(_ agent: String) -> some View {
        if let bot = model.bots.values.first(where: { $0.hqAgent == agent }) {
            CharacterAvatar(bot: bot, size: size, animated: false)
        } else {
            InitialFace(text: agent, size: size)
        }
    }
}

/// An agent with no bot to draw: its first letter on the panel colour.
struct InitialFace: View {
    let text: String
    var size: CGFloat = 28

    var body: some View {
        Text(text.prefix(1).uppercased()).font(.caption.weight(.semibold)).foregroundStyle(Palette.text)
            .frame(width: size, height: size).background(Palette.bubbleAgent, in: Circle())
    }
}

/// A pill that fixes something ("Sign in", "Give"). Disabled while its work runs, so a double tap does nothing.
struct FixPill: View {
    let label: String
    var busy = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(label).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
                .padding(.horizontal, 16).padding(.vertical, 7)
                .background(Palette.bubbleAgent, in: Capsule())
                .opacity(busy ? 0.4 : 1)
        }
        .buttonStyle(.plain)
        .disabled(busy)
    }
}
