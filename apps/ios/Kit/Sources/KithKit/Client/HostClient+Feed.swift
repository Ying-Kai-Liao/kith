import Foundation

/// `feedAsks`' answer with the app's own `Entry` (the contract's carries the card as untyped JSON): the open asks oldest
/// first, the host rev they were read at, and how many more there are past the 50 sent.
public struct FeedAsksAnswer: Decodable, Sendable {
    public var asks: [Entry]
    public var rev: Int64
    public var more: Int64

    public init(asks: [Entry], rev: Int64, more: Int64) {
        self.asks = asks
        self.rev = rev
        self.more = more
    }
}

/// `memberFeed`' answer with the app's own `Entry` for the asks that name the person (same reason as `FeedAsksAnswer`).
public struct MemberFeedAnswer: Decodable, Sendable {
    public var asks: [Entry]
    public var posts: [HostContract.MemberPost]
    public var next: Int64?

    public init(asks: [Entry], posts: [HostContract.MemberPost], next: Int64? = nil) {
        self.asks = asks
        self.posts = posts
        self.next = next
    }
}

/// What the Feed screen asks of the computer (serve/host/src/api/feed.rs, owner only). A host from before the Feed
/// answers "unknown method" (`isUnknownMethod`); one before likes or the route answers "not yet".
public protocol FeedHost: Sendable {
    func feed(before: Int64?, limit: Int64?) async throws -> HostContract.Feed
    func likePost(id: String, liked: Bool) async throws -> HostContract.Post
    func hidePost(id: String, hidden: Bool) async throws -> HostContract.Post
    func stories() async throws -> [HostContract.Story]
    func feedRoute(text: String) async throws -> HostContract.FeedRoute
    /// The owner's open asks (an older host answers "unknown method").
    func feedAsks() async throws -> FeedAsksAnswer
    /// An invited person's Feed on this computer (an older host answers "unknown method").
    func memberFeed(before: Int64?, limit: Int64?) async throws -> MemberFeedAnswer
    /// An invited person's own use this month, per agent they hold.
    func myUsage() async throws -> HostContract.MyUsage
    /// The existing `send`, for a reply in a post's chat and thread and for the bottom box.
    func sendText(botId: String, threadId: String?, text: String, clientNonce: String) async throws
    /// A shot's bytes (the file meta a post carries), read through the post's source entry.
    func shotBytes(entryId: String, file: SharedFile) async -> Data?
}

/// A host double that predates the member methods answers as an older host does.
public extension FeedHost {
    func memberFeed(before: Int64?, limit: Int64?) async throws -> MemberFeedAnswer {
        throw NSError(domain: "kith", code: 1, userInfo: [NSLocalizedDescriptionKey: "unknown method"])
    }

    func myUsage() async throws -> HostContract.MyUsage {
        throw NSError(domain: "kith", code: 1, userInfo: [NSLocalizedDescriptionKey: "unknown method"])
    }
}

public extension HostClient {
    func memberFeed(before: Int64?, limit: Int64?) async throws -> MemberFeedAnswer {
        try await call(.memberFeed, HostContract.MemberFeedParams(before: before, limit: limit))
    }

    func myUsage() async throws -> HostContract.MyUsage {
        try await call(.myUsage, HostContract.MyUsageParams())
    }

    /// The owner's agent as an invited person is told of it (its owner's name, among other things).
    func agentCard(agent: String) async throws -> HostContract.AgentCard {
        try await call(.agentCard, HostContract.AgentCardParams(agent: agent))
    }

    func feed(before: Int64?, limit: Int64?) async throws -> HostContract.Feed {
        try await call(.feed, HostContract.FeedParams(before: before, limit: limit))
    }

    func likePost(id: String, liked: Bool) async throws -> HostContract.Post {
        let res: HostContract.PostAnswer = try await call(.likePost, HostContract.LikePostParams(id: id, liked: liked))
        return res.post
    }

    func hidePost(id: String, hidden: Bool) async throws -> HostContract.Post {
        let res: HostContract.PostAnswer = try await call(.hidePost, HostContract.HidePostParams(id: id, hidden: hidden))
        return res.post
    }

    func stories() async throws -> [HostContract.Story] {
        let res: HostContract.Stories = try await call(.stories, HostContract.StoriesParams())
        return res.stories
    }

    func feedRoute(text: String) async throws -> HostContract.FeedRoute {
        try await call(.feedRoute, HostContract.FeedRouteParams(text: text))
    }

    func feedAsks() async throws -> FeedAsksAnswer {
        try await call(.feedAsks, HostContract.FeedAsksParams())
    }

    func sendText(botId: String, threadId: String?, text: String, clientNonce: String) async throws {
        _ = try await send(botId: botId, text: text, clientNonce: clientNonce, threadId: threadId)
    }

    func shotBytes(entryId: String, file: SharedFile) async -> Data? {
        guard let id = UUID(uuidString: file.id) else { return nil }
        let cache = URL.cachesDirectory.appending(path: "kith-shared").appending(path: id.uuidString)
        return try? await FileDownload().bytes(client: self, entryId: entryId, file: file, cache: cache)
    }
}

extension HostClient: FeedHost {}
