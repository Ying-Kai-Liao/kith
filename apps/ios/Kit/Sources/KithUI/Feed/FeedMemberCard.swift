import KithKit
import SwiftUI

/// What the Feed reads of one computer the account was invited to: its store (which holds the `memberFeed` page) and
/// whose it is. Plain reads, like `FeedAskSource`.
@MainActor
public struct FeedMemberSource: Identifiable {
    public let id: ComputerID
    let owner: String
    let feed: FeedStore
    let granted: () -> [GrantedAgent]?

    public init(id: ComputerID, owner: String, feed: FeedStore, granted: @escaping () -> [GrantedAgent]?) {
        self.id = id
        self.owner = owner
        self.feed = feed
        self.granted = granted
    }

    public init(store: BotStore, owner: String) {
        self.init(id: store.computer.id, owner: owner, feed: store.feed, granted: { store.hello?.grantedAgents })
    }

    var posts: [MemberFeedPost] {
        MemberFeed.posts(feed.memberPosts, computer: id, owner: owner, granted: granted())
    }
}

/// A post from a chat the person is in on someone else's computer: flat like the owner's card, with no like, hide or
/// reply (the host gives a person none of those). Tapping it opens the chat it points at.
struct MemberFeedCard: View {
    let item: MemberFeedPost
    let feed: FeedStore
    let onOpen: (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void

    private var post: HostContract.MemberPost { item.post }
    private var agentBot: Bot? { feed.agentBot(post.agent) }
    private var label: String {
        MemberFeed.label(agent: agentBot?.name ?? post.agent, owner: item.owner, shared: item.shared)
    }

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            FeedFace(bot: agentBot, agent: post.agent, size: 40)
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Text(label).font(KithText.secondary.font).fontWeight(.semibold).foregroundStyle(Palette.ink)
                    if let context { Text(context).font(KithText.secondary.font).foregroundStyle(Palette.ink2) }
                    Text("\u{00B7} " + RelativeTime.short(Date(timeIntervalSince1970: Double(post.updatedAt) / 1000)))
                        .font(KithText.secondary.font).foregroundStyle(Palette.muted)
                    Spacer(minLength: 0)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(post.title).font(KithText.topBar.font).foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
                    if !post.line.isEmpty {
                        Text(post.line).font(KithText.body.font).foregroundStyle(Palette.ink2).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
        .padding(.horizontal, KithSpacing.gutter)
        .padding(.vertical, 12)
        .contentShape(Rectangle())
        .onTapGesture { onOpen(item.computer, post.source.chat, post.source.entry) }
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 0.5) }
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens the chat")
    }

    /// The chat it came from, in the header after the agent's name ("video  5 Dec demo · 2m"); nothing when the app
    /// doesn't know the chat.
    private var context: String? { feed.chat(post.source.chat)?.name }
}
