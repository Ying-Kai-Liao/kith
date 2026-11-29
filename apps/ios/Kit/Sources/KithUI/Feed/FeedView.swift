import KithKit
import SwiftUI

/// The owner's Feed: rings on top, a card per post, the bottom box. The one entry the app's slot hosts; it makes
/// no navigation of its own: "open in chat" and a ring go through `onOpenChat`.
public struct FeedView: View {
    let feed: FeedStore
    let composer: FeedComposer
    let onOpenChat: (_ chat: String, _ entry: String?) -> Void
    let attach: FeedAttach?
    /// "Your turn": the open asks of every owned computer, and where a key row opens.
    let asks: [FeedAskSource]
    let onOpenAsk: (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void
    @State private var page: FeedPageRoute?

    public init(feed: FeedStore, composer: FeedComposer, attach: FeedAttach? = nil, asks: [FeedAskSource] = [],
                onOpenAsk: @escaping (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void = { _, _, _ in },
                onOpenChat: @escaping (_ chat: String, _ entry: String?) -> Void) {
        self.feed = feed
        self.composer = composer
        self.attach = attach
        self.asks = asks
        self.onOpenAsk = onOpenAsk
        self.onOpenChat = onOpenChat
    }

    /// `stores`: every computer this account owns; the Feed's posts come from `store`, the asks from all of them.
    public init(store: BotStore, stores: [BotStore], attach: FeedAttach? = nil,
                onOpenAsk: @escaping (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void,
                onOpenChat: @escaping (_ chat: String, _ entry: String?) -> Void) {
        self.init(feed: store.feed, composer: store.feedComposer, attach: attach, asks: stores.map { FeedAskSource(store: $0) },
                  onOpenAsk: onOpenAsk, onOpenChat: onOpenChat)
    }

    public var body: some View {
        content
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if feed.phase != .needsUpdate { FeedDock(composer: composer, feed: feed, onOpenChat: onOpenChat, attach: attach) }
            }
            .task { await load() }
            .fullScreenCover(item: $page) { route in
                FeedPageReader(route: route, feed: feed) { chat, entry in
                    page = nil
                    onOpenChat(chat, entry)
                }
            }
            .alert("Feed", isPresented: Binding(get: { feed.notice != nil }, set: { if !$0 { feed.notice = nil } })) {
                Button("OK") { feed.notice = nil }
            } message: { Text(feed.notice ?? "") }
    }

    /// The posts and every computer's asks, on appear and on pull to refresh.
    @MainActor private func load() async {
        let posts = feed
        let owned = asks.map(\.feed)
        await withTaskGroup(of: Void.self) { group in
            group.addTask { await posts.load() }
            for asking in owned { group.addTask { await asking.loadAsks() } }
        }
    }

    @ViewBuilder
    private var content: some View {
        switch feed.phase {
        case .needsUpdate:
            note("Update Kith on your Mac to see the Feed.", systemImage: "arrow.down.circle")
        case .offline(let why) where feed.posts.isEmpty:
            note(why, systemImage: "wifi.slash")
        case .idle, .loading:
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        default:
            list
        }
    }

    private var list: some View {
        ScrollView {
            LazyVStack(spacing: 0) {
                FeedAsksSection(sources: asks, onOpen: onOpenAsk)
                FeedStoriesRow(feed: feed, onOpenChat: onOpenChat).padding(.bottom, 10)
                if feed.posts.isEmpty {
                    note("Nothing new. Posts from your agents show up here.", systemImage: "sparkles")
                        .frame(minHeight: 280)
                }
                ForEach(feed.posts, id: \.id) { post in
                    FeedCard(post: post, feed: feed, onOpenChat: onOpenChat, onOpenPage: { page = $0 })
                        .task { if post.id == feed.posts.last?.id { await feed.loadMore() } }
                }
            }
            .padding(.vertical, 8)
        }
        .refreshable { await load() }
        .scrollDismissesKeyboard(.interactively)
    }

    private func note(_ text: String, systemImage: String) -> some View {
        VStack(spacing: 10) {
            Image(systemName: systemImage).font(.system(size: 28)).foregroundStyle(Palette.faint)
            Text(text).font(KithText.body.font).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
