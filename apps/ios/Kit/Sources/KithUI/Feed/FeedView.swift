import KithKit
import SwiftUI

/// The owner's Feed: rings on top, a card per post, the bottom box. The one entry the app's slot hosts; it makes
/// no navigation of its own: "open in chat" and a ring go through `onOpenChat`.
public struct FeedView: View {
    /// The owner's Feed; nil for an account that owns no computer (only `members` feed it).
    let feed: FeedStore?
    let composer: FeedComposer?
    /// Computers this account was invited to: their `memberFeed` posts merge in by time.
    let members: [FeedMemberSource]
    let onOpenChat: (_ chat: String, _ entry: String?) -> Void
    let attach: FeedAttach?
    /// "Your turn": the open asks of every owned computer, and where a key row opens.
    let asks: [FeedAskSource]
    let onOpenAsk: (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void
    @State private var page: FeedPageRoute?
    @State private var firstLoadDone = false
    @State private var askSheet: AskSheetRequest?

    public init(feed: FeedStore?, composer: FeedComposer?, members: [FeedMemberSource] = [], attach: FeedAttach? = nil, asks: [FeedAskSource] = [],
                onOpenAsk: @escaping (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void = { _, _, _ in },
                onOpenChat: @escaping (_ chat: String, _ entry: String?) -> Void) {
        self.feed = feed
        self.composer = composer
        self.members = members
        self.attach = attach
        self.asks = asks
        self.onOpenAsk = onOpenAsk
        self.onOpenChat = onOpenChat
    }

    /// `stores`: every computer this account owns; the Feed's posts come from `store`, the asks from all of them.
    public init(store: BotStore?, stores: [BotStore], members: [FeedMemberSource] = [], attach: FeedAttach? = nil,
                memberAsks: [FeedAskSource] = [],
                onOpenAsk: @escaping (_ computer: ComputerID, _ chat: String, _ entry: String?) -> Void,
                onOpenChat: @escaping (_ chat: String, _ entry: String?) -> Void) {
        self.init(feed: store?.feed, composer: store?.feedComposer, members: members, attach: attach,
                  asks: stores.map { FeedAskSource(store: $0) } + memberAsks,
                  onOpenAsk: onOpenAsk, onOpenChat: onOpenChat)
    }

    public var body: some View {
        content
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if let feed, let composer, feed.phase != .needsUpdate { FeedDock(composer: composer, feed: feed, onOpenChat: onOpenChat, attach: attach) }
            }
            .task { await load() }
            .askSheet($askSheet, sources: asks)
            .fullScreenCover(item: $page) { route in
                if let feed {
                    FeedPageReader(route: route, feed: feed) { chat, entry in
                        page = nil
                        onOpenChat(chat, entry)
                    }
                }
            }
            .alert("Feed", isPresented: Binding(get: { feed?.notice != nil }, set: { if !$0 { feed?.notice = nil } })) {
                Button("OK") { feed?.notice = nil }
            } message: { Text(feed?.notice ?? "") }
    }

    /// The posts and every computer's asks, on appear and on pull to refresh.
    @MainActor private func load() async {
        let posts = feed
        // An invited-to computer's store holds its asks as part of `memberFeed`, so only owned ones are asked here.
        let memberIds = Set(members.map(\.id))
        let owned = asks.filter { !memberIds.contains($0.id) }.map(\.feed)
        let invited = members.map(\.feed)
        await withTaskGroup(of: Void.self) { group in
            if let posts { group.addTask { await posts.load() } }
            for asking in owned { group.addTask { await asking.loadAsks() } }
            for member in invited { group.addTask { await member.loadMember() } }
        }
        firstLoadDone = true
        #if DEBUG
        // `-kithDemoScreens asks-sheet` / `asks-key` / `asks-answered` / `asks-key-keyboard`: the sheet open on the Command
        // card, or on the Key card.
        if let name = DemoScreens.name, ["asks-sheet", "asks-key", "asks-answered", "asks-key-keyboard", "asks-invitee"].contains(name), askSheet == nil {
            askSheet = AskSheetRequest(entryId: name.hasPrefix("asks-key") ? "ask-3" : name == "asks-invitee" ? nil : "ask-1")
        }
        #endif
    }

    @ViewBuilder
    private var content: some View {
        if let feed {
            switch feed.phase {
            case .needsUpdate:
                note("Update Kith on your Mac to see the Feed.", systemImage: "arrow.down.circle")
            case .offline(let why) where feed.posts.isEmpty && memberPosts.isEmpty:
                note(why, systemImage: "wifi.slash")
            case .idle, .loading:
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            default:
                list
            }
        } else if firstLoadDone || members.allSatisfy(\.feed.memberLoaded) {
            list
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var memberPosts: [MemberFeedPost] { members.flatMap(\.posts) }

    private var list: some View {
        ScrollView {
            LazyVStack(spacing: 0) {
                FeedAsksSection(sources: asks)
                let ring = AskQueue.cards(computers: asks.map(\.computer))
                let face = FeedAskSource.face(of: ring, in: asks)
                if let feed {
                    FeedStoriesRow(feed: feed, asks: ring, askFace: face.bot, askFaceName: face.name,
                                   onOpenAsks: { askSheet = AskSheetRequest() }, onOpenChat: onOpenChat)
                        .padding(.bottom, 10)
                } else if !ring.isEmpty {
                    // An invitee has no stories of their own, only the asks they can answer.
                    HStack {
                        AskStory(cards: ring, face: face.bot, faceName: face.name) { askSheet = AskSheetRequest() }
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, KithSpacing.gutter).padding(.top, 6).padding(.bottom, 10)
                }
                let rows = MemberFeed.merge(owned: feed?.posts ?? [], member: memberPosts)
                if rows.isEmpty {
                    note(feed == nil ? "Nothing new yet. Posts from chats you\u{2019}re in show up here." : "Nothing new. Posts from your agents show up here.",
                         systemImage: "sparkles")
                        .frame(minHeight: 280)
                }
                ForEach(rows) { item in
                    switch item {
                    case .owner(let post):
                        if let feed {
                            FeedCard(post: post, feed: feed, onOpenChat: onOpenChat, onOpenPage: { page = $0 })
                                .task { if post.id == feed.posts.last?.id { await feed.loadMore() } }
                        }
                    case .member(let post):
                        if let source = members.first(where: { $0.id == post.computer }) {
                            MemberFeedCard(item: post, feed: source.feed, onOpen: onOpenAsk)
                                .task { if post.id == memberPosts.last?.id { await source.feed.loadMoreMember() } }
                        }
                    }
                }
                if feed == nil {
                    Text(MemberFeed.endLine).kithText(.secondary).foregroundStyle(Palette.muted)
                        .frame(maxWidth: .infinity).padding(.vertical, 24)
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
