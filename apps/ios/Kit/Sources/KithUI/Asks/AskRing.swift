import KithKit
import SwiftUI

/// The story ring of waiting asks: one arc per ask in the asking agent's colours, the oldest asker's face in the
/// middle, the ink count badge on its corner. Nothing waiting draws nothing, so callers need no empty check.
struct AskRing: View {
    let cards: [FeedAskCard]
    /// The oldest asker's face.
    let face: Bot?
    let faceName: String
    var size: CGFloat = 52

    var body: some View {
        if !cards.isEmpty {
            let inset: CGFloat = size >= 44 ? 3 : 2
            let line: CGFloat = size >= 44 ? 2.5 : 2
            FeedFace(bot: face, agent: faceName, size: size)
                .padding(inset)
                .background { AskArcs(cards: cards, line: line) }
                .overlay(alignment: .topTrailing) { CountBadge(cards.count).offset(x: 6, y: -6) }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(AskQueue.headline(cards.count))
                .accessibilityAddTraits(.isButton)
        }
    }
}

/// One arc per ask with a small gap between; a single ask is a whole circle.
struct AskArcs: View {
    let cards: [FeedAskCard]
    let line: CGFloat

    var body: some View {
        let n = cards.count
        let gap = n == 1 ? 0.0 : min(0.04, 0.5 / Double(n))
        ZStack {
            ForEach(Array(cards.enumerated()), id: \.element.id) { index, card in
                let tint = AgentTint.resolve(card.color)
                let from = Double(index) / Double(n) + gap / 2
                let to = Double(index + 1) / Double(n) - gap / 2
                Circle()
                    .trim(from: from, to: to)
                    .stroke(LinearGradient(colors: [tint.a, tint.b], startPoint: .topLeading, endPoint: .bottomTrailing),
                            style: StrokeStyle(lineWidth: line, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                    .padding(line / 2)
            }
        }
    }
}

/// The Feed's first story: the ring with "Needs you" under it.
struct AskStory: View {
    let cards: [FeedAskCard]
    let face: Bot?
    let faceName: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 4) {
                AskRing(cards: cards, face: face, faceName: faceName)
                Text("Needs you").font(KithText.label.font).fontWeight(.semibold).foregroundStyle(Palette.ink)
                    .lineLimit(1).frame(width: 64)
            }
        }
        .buttonStyle(.plain)
    }
}

/// The strip on top of Work: "3 asks need you" and the asks by name; a tap opens the sheet.
struct AskStrip: View {
    let cards: [FeedAskCard]
    let face: Bot?
    let faceName: String
    let action: () -> Void

    var body: some View {
        if !cards.isEmpty {
            Button(action: action) {
                HStack(spacing: 12) {
                    AskRing(cards: cards, face: face, faceName: faceName, size: 36)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(AskQueue.headline(cards.count)).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                        Text(AskQueue.subtitle(cards)).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right").font(.footnote).foregroundStyle(Palette.muted)
                }
                .padding(.horizontal, 4)
                .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Opens the asks")
        }
    }
}

extension FeedAskSource {
    /// The face and name of the oldest asker among `cards`, looked up on the computers' chats.
    @MainActor static func face(of cards: [FeedAskCard], in sources: [FeedAskSource]) -> (bot: Bot?, name: String) {
        guard let first = cards.first else { return (nil, "") }
        let bot = sources.first { $0.id == first.computerId }?.bots()[first.chat]
        return (bot, bot?.name ?? first.entry?.data.agent ?? "Agent")
    }
}
