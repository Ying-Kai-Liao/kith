import KithKit
import SwiftUI

/// Rings for the chats where an agent spoke in the last three hours. Ringed in the agent's own colours when there is something unread, a hairline when not.
/// It re-reads the clock every minute so a ring ends on time without a refetch.
struct FeedStoriesRow: View {
    let feed: FeedStore
    /// The permission asks waiting on this person: the ring that leads the row (none: no ring).
    var asks: [FeedAskCard] = []
    var askFace: Bot?
    var askFaceName = ""
    var onOpenAsks: () -> Void = {}
    let onOpenChat: (_ chat: String, _ entry: String?) -> Void

    var body: some View {
        TimelineView(.everyMinute) { context in
            let live = feed.liveStories(now: context.date)
            if !live.isEmpty || !asks.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 14) {
                        if !asks.isEmpty { AskStory(cards: asks, face: askFace, faceName: askFaceName, action: onOpenAsks) }
                        ForEach(live, id: \.chat) { story in
                            Button { onOpenChat(story.chat, story.lastEntryId) } label: { ring(story) }
                                .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, KithSpacing.gutter)
                    .padding(.top, 6)
                }
            }
        }
    }

    /// Unread: the agent's colour pair as a 140deg gradient (v52's `.f-ring`); read: the quiet hairline.
    private func ringStyle(_ story: HostContract.Story, _ bot: Bot?) -> AnyShapeStyle {
        guard story.unread > 0 else { return AnyShapeStyle(Palette.line) }
        let tint = AgentTint.resolve(bot?.avatarColor)
        return AnyShapeStyle(LinearGradient(colors: [tint.a, tint.b], startPoint: UnitPoint(x: 0.17, y: 0.04), endPoint: UnitPoint(x: 0.83, y: 0.96)))
    }

    private func ring(_ story: HostContract.Story) -> some View {
        let bot = feed.chat(story.chat)
        let name = bot?.name ?? story.agent ?? "Chat"
        return VStack(spacing: 4) {
            FeedFace(bot: bot, agent: story.agent ?? name, size: 52)
                .padding(3)
                .overlay(Circle().strokeBorder(ringStyle(story, bot), lineWidth: story.unread > 0 ? 2 : 1))
            Text(name).font(KithText.label.font).foregroundStyle(Palette.ink2).lineLimit(1).frame(width: 64)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(story.unread > 0 ? "\(name), \(story.unread) unread" : name)
    }
}
