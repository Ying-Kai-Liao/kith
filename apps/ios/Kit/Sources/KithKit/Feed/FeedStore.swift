import Foundation
import ImageIO
import Observation

/// The owner's Feed: posts newest first, the stories ring above it, and the actions on a card (like, hide, reply).
/// Posts arrive by `feed` pages and by `post` events; an event replaces a post by id when its rev is newer.
@MainActor
@Observable
public final class FeedStore {
    public enum Phase: Equatable, Sendable {
        case idle, loading, ready
        /// Could not reach the computer and nothing is loaded.
        case offline(String)
        /// The computer is from before the Feed: show a short "update your Mac" note.
        case needsUpdate
    }

    public private(set) var posts: [HostContract.Post] = []
    public private(set) var stories: [HostContract.Story] = []
    public private(set) var phase: Phase = .idle
    public private(set) var hasMore = false
    public private(set) var loadingMore = false
    /// Posts with a reply on its way, so a second tap or a second send does nothing.
    public private(set) var replying: Set<String> = []
    /// A short line for an action that failed (never for "not yet").
    public var notice: String?
    /// The owner's open asks on this computer, by entry id. Only `feedAsks` and the entry events write it.
    public private(set) var asks: [String: Entry] = [:]
    /// The host is from before `feedAsks`: the section stays out, with no error.
    public private(set) var asksUnsupported = false
    /// The newest `feedAsks` read applied so far (its host rev).
    @ObservationIgnored private(set) var floor: Int64 = 0
    /// The rev of the newest state seen per ask id above `floor`; at or below it, `floor` says it.
    @ObservationIgnored private(set) var known: [String: Int64] = [:]

    /// An invited person's posts on this computer (`memberFeed`), newest first. Empty on an owner's computer.
    public private(set) var memberPosts: [HostContract.MemberPost] = []
    /// A first `memberFeed` read has come back, whatever it said: until then a Feed with nothing else shows a spinner.
    public private(set) var memberLoaded = false
    @ObservationIgnored private var memberNext: Int64?
    @ObservationIgnored private var memberLoading = false
    @ObservationIgnored private var next: Int64?
    @ObservationIgnored private var likesPending: Set<String> = []
    @ObservationIgnored private var storiesTask: Task<Void, Never>?
    @ObservationIgnored private let host: @MainActor () -> (any FeedHost)?
    @ObservationIgnored private let chats: @MainActor () -> [Bot]
    @ObservationIgnored private let storyDebounce: Duration
    @ObservationIgnored private let pageSize: Int64

    public init(host: @escaping @MainActor () -> (any FeedHost)?, chats: @escaping @MainActor () -> [Bot],
                storyDebounce: Duration = .seconds(2), pageSize: Int64 = 30) {
        self.host = host
        self.chats = chats
        self.storyDebounce = storyDebounce
        self.pageSize = pageSize
    }

    // MARK: loading

    /// The newest page, when the Feed appears and on pull to refresh. Stories load with it.
    public func load() async {
        guard let host = host() else {
            if posts.isEmpty { phase = .offline("Not connected to your computer.") }
            return
        }
        retryFailedShots()
        if posts.isEmpty { phase = .loading }
        do {
            let page = try await host.feed(before: nil, limit: pageSize)
            posts = Self.ordered(page.posts.filter { !$0.hidden })
            next = page.next
            hasMore = page.next != nil
            phase = .ready
        } catch {
            if isUnknownMethod(error) { phase = .needsUpdate } else if posts.isEmpty { phase = .offline(error.localizedDescription) }
            return
        }
        await loadStories()
    }

    /// The page after the last one, when the list scrolls near its end.
    public func loadMore() async {
        guard let before = next, !loadingMore, let host = host() else { return }
        loadingMore = true
        defer { loadingMore = false }
        guard let page = try? await host.feed(before: before, limit: pageSize) else { return }
        let known = Set(posts.map(\.id))
        posts = Self.ordered(posts + page.posts.filter { !known.contains($0.id) && !$0.hidden })
        next = page.next
        hasMore = page.next != nil
    }

    public func loadStories() async {
        guard let host = host() else { return }
        do {
            stories = try await host.stories()
        } catch {
            // An older host has none; a failed read keeps the last rings, which expire on their own.
            if isUnknownMethod(error) || isNotYet(error) { stories = [] }
        }
    }

    /// An agent said something in some chat: the rings may have changed. Refetched at most once per quiet 2 s.
    public func entryArrived() {
        guard phase == .ready else { return }
        storiesTask?.cancel()
        let wait = storyDebounce
        storiesTask = Task { [weak self] in
            try? await Task.sleep(for: wait)
            guard !Task.isCancelled else { return }
            await self?.loadStories()
        }
    }

    /// The rings still lit at `now`: a ring ends three hours after the agent's last word.
    public func liveStories(now: Date = .now) -> [HostContract.Story] {
        let ms = Int64(now.timeIntervalSince1970 * 1000)
        return stories.filter { $0.isLive(nowMs: ms) }
    }

    // MARK: an invited person's Feed

    public var memberHasMore: Bool { memberNext != nil }

    /// The newest page of what the person is shown here, and the asks that name them. One request at a time; a host
    /// without `memberFeed` or one that is away leaves it empty, with no error.
    public func loadMember() async {
        guard !memberLoading else { return }
        memberLoading = true
        defer { memberLoading = false; memberLoaded = true }
        guard let host = host() else { return }
        guard let page = try? await host.memberFeed(before: nil, limit: pageSize) else { return }
        memberPosts = page.posts.sorted { $0.updatedAt > $1.updatedAt }
        memberNext = page.next
        asks = Dictionary(page.asks.filter(Self.isOpenMemberAsk).map { ($0.id, $0) }, uniquingKeysWith: { _, new in new })
    }

    public func loadMoreMember() async {
        guard let before = memberNext, !memberLoading, let host = host() else { return }
        memberLoading = true
        defer { memberLoading = false }
        guard let page = try? await host.memberFeed(before: before, limit: pageSize) else { return }
        let known = Set(memberPosts.map(\.id))
        memberPosts = (memberPosts + page.posts.filter { !known.contains($0.id) }).sorted { $0.updatedAt > $1.updatedAt }
        memberNext = page.next
    }

    /// A pending permission the host says this person can answer.
    static func isOpenMemberAsk(_ e: Entry) -> Bool {
        e.kind == "permission" && e.data.status == "pending" && (e.data.canAnswer ?? true)
    }

    /// A permission `entry` event on an invited-to computer: the ask opens or closes at once.
    public func memberAskEvent(_ e: Entry) {
        guard e.kind == "permission" else { return }
        if Self.isOpenMemberAsk(e) { asks[e.id] = e } else { asks[e.id] = nil }
    }

    #if DEBUG
    /// The invitee demo's Feed: posts and asks as a host would have answered.
    public func seedMember(posts: [HostContract.MemberPost], asks: [Entry]) {
        memberPosts = posts
        self.asks = Dictionary(asks.map { ($0.id, $0) }, uniquingKeysWith: { _, new in new })
        memberLoaded = true
    }
    #endif

    // MARK: asks (design: feed-your-turn.md section 2)

    /// The open asks, oldest first.
    public var openAsks: [Entry] {
        asks.values.sorted { $0.createdAt != $1.createdAt ? $0.createdAt < $1.createdAt : $0.id < $1.id }
    }

    /// A card shows while it is a pending permission the owner answers.
    static func isOpenAsk(_ e: Entry) -> Bool {
        e.kind == "permission" && e.data.status == "pending" && (e.data.approver == nil || e.data.approver == "owner")
    }

    /// Reads the list from the computer and merges it by rev. An older host leaves the section out.
    public func loadAsks() async {
        guard let host = host() else { return }
        do {
            let answer = try await host.feedAsks()
            asksUnsupported = false
            applyAnswer(answer.asks, rev: answer.rev)
        } catch {
            if isUnknownMethod(error) || isNotYet(error) {
                asksUnsupported = true
                asks = [:]
            }
        }
    }

    /// A permission `entry` event, whatever the chat's window. Applies only when newer than what is known of the id.
    public func askEvent(_ e: Entry) {
        guard e.kind == "permission", e.rev > (known[e.id] ?? floor) else { return }
        known[e.id] = e.rev
        if Self.isOpenAsk(e) { asks[e.id] = e } else { asks[e.id] = nil }
    }

    /// The chat is gone: so are its asks.
    public func dropAsks(chat: String) {
        asks = asks.filter { $0.value.botId != chat }
    }

    /// The host's database changed: its revs mean nothing against ours.
    public func resetAsks() {
        asks = [:]
        known = [:]
        floor = 0
    }

    /// A `feedAsks` answer read at `rev`: an answer at or below `floor` is stale. Otherwise each id held or listed whose
    /// newest state is not newer than `rev` takes the answer's state; the list is never replaced whole, so a read from
    /// before a close can't bring that ask back.
    func applyAnswer(_ listed: [Entry], rev w: Int64) {
        guard w > floor else { return }
        var byId: [String: Entry] = [:]
        for e in listed where byId[e.id].map({ e.rev >= $0.rev }) ?? true { byId[e.id] = e }
        for id in Set(asks.keys).union(byId.keys) where (known[id] ?? floor) <= w {
            if let e = byId[id], Self.isOpenAsk(e) { asks[id] = e } else { asks[id] = nil }
            known[id] = w
        }
        floor = w
        known = known.filter { $0.value > floor }
    }

    // MARK: events

    /// A `post` event: a hidden post leaves, a newer rev replaces by id, an older one is ignored. A post that
    /// belongs below the pages not loaded yet waits for its page.
    public func apply(_ post: HostContract.Post) {
        guard phase == .ready else { return }
        if post.hidden {
            posts.removeAll { $0.id == post.id }
            return
        }
        if let i = posts.firstIndex(where: { $0.id == post.id }) {
            guard post.rev > posts[i].rev else { return }
            posts[i] = post
        } else {
            if hasMore, let last = posts.last, post.updatedAt < last.updatedAt { return }
            posts.append(post)
        }
        posts = Self.ordered(posts)
    }

    private static func ordered(_ posts: [HostContract.Post]) -> [HostContract.Post] {
        posts.enumerated().sorted { a, b in
            a.element.updatedAt != b.element.updatedAt ? a.element.updatedAt > b.element.updatedAt : a.offset < b.offset
        }.map(\.element)
    }

    // MARK: actions

    /// Likes or takes back the like at once and asks the computer; a refusal puts it back. A host that answers
    /// "not yet" (likes come later than the Feed) puts it back without a word.
    public func toggleLike(_ id: String) async {
        guard let i = posts.firstIndex(where: { $0.id == id }), !likesPending.contains(id), let host = host() else { return }
        let was = posts[i].liked
        posts[i].liked = !was
        likesPending.insert(id)
        defer { likesPending.remove(id) }
        do {
            let answer = try await host.likePost(id: id, liked: !was)
            if let j = posts.firstIndex(where: { $0.id == id }), answer.rev >= posts[j].rev { posts[j] = answer }
        } catch {
            if let j = posts.firstIndex(where: { $0.id == id }) { posts[j].liked = was }
            if !isNotYet(error) { notice = error.localizedDescription }
        }
    }

    public func hide(_ id: String) async {
        guard let i = posts.firstIndex(where: { $0.id == id }), let host = host() else { return }
        let post = posts.remove(at: i)
        do {
            _ = try await host.hidePost(id: id, hidden: true)
        } catch {
            if !posts.contains(where: { $0.id == id }) { posts = Self.ordered(posts + [post]) }
            if !isNotYet(error) { notice = error.localizedDescription }
        }
    }

    // MARK: replies

    /// The chat is gone from the roster (a roster that hasn't loaded says nothing is gone).
    public func isChatRemoved(_ post: HostContract.Post) -> Bool {
        let all = chats()
        return !all.isEmpty && !all.contains { $0.id == post.source.chat }
    }

    /// Who an @ chip can name in the post's chat: nobody in a 1:1, the members of a group.
    public func mentionable(in post: HostContract.Post) -> [Bot] {
        let all = chats()
        guard let chat = all.first(where: { $0.id == post.source.chat }), chat.isGroup else { return [] }
        return chat.members.compactMap { id in all.first { $0.id == id } }
    }

    public func chat(_ id: String) -> Bot? { chats().first { $0.id == id } }

    /// The agent's own chat bot: its face and name on a card or a ring.
    public func agentBot(_ agent: String) -> Bot? { chats().first { !$0.isGroup && $0.hqAgent == agent } }

    /// Sends into the post's chat and thread. False (the box keeps its text) when it did not go.
    public func reply(to post: HostContract.Post, text: String) async -> Bool {
        let body = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !body.isEmpty, !replying.contains(post.id), !isChatRemoved(post), let host = host() else { return false }
        replying.insert(post.id)
        defer { replying.remove(post.id) }
        do {
            try await host.sendText(botId: post.source.chat, threadId: post.source.thread, text: body, clientNonce: UUID().uuidString)
            return true
        } catch {
            notice = error.localizedDescription
            return false
        }
    }

    public func shot(for post: HostContract.Post, file: SharedFile) async -> Data? {
        guard let entry = post.source.entry, let host = host() else { return nil }
        return await host.shotBytes(entryId: entry, file: file)
    }

    /// What a page card's picture is doing. A picture that can't be read is `.failed`, and the card shows its plain
    /// title card instead of a grey box.
    public enum ShotState: Equatable, Sendable {
        case loading
        case loaded(Data)
        case failed
    }

    /// Shot reads by the file's sha256 (a new version has a new one). A read that failed stays failed until the next
    /// refresh (`load`), so scrolling a card on and off screen asks the computer once, not on every appear.
    public private(set) var shots: [String: ShotState] = [:]
    /// Bumped by a refresh: a card's `.task` keys on it to try a failed picture once more.
    public private(set) var shotRetry = 0
    @ObservationIgnored private var shotReads: Set<String> = []

    public func shotState(_ file: SharedFile) -> ShotState { shots[file.sha256] ?? .loading }

    /// Reads a page's picture once per sha256: a result (either way) is kept, and a read in flight is not started twice.
    public func loadShot(for post: HostContract.Post, file: SharedFile) async {
        let key = file.sha256
        if let state = shots[key], state != .loading { return }
        guard shotReads.insert(key).inserted else { return }
        defer { shotReads.remove(key) }
        if let data = await shot(for: post, file: file), Self.isImage(data) {
            shots[key] = .loaded(data)
        } else {
            shots[key] = .failed
        }
    }

    /// Bytes an image decoder accepts: an error page served in place of a picture must not become a grey box.
    static func isImage(_ data: Data) -> Bool {
        CGImageSourceCreateWithData(data as CFData, nil).map { CGImageSourceGetCount($0) > 0 } ?? false
    }

    /// A refresh gives failed pictures another go; loaded ones stay.
    func retryFailedShots() {
        guard shots.values.contains(.failed) else { return }
        shots = shots.filter { $0.value != .failed }
        shotRetry += 1
    }

    /// A page's html, read the same way as a shot: through the post's source entry, cached under caches.
    public func pageBytes(for post: HostContract.Post, file: SharedFile) async -> Data? {
        await shot(for: post, file: file)
    }
}

/// The host's answer from before a method has its body.
func isNotYet(_ error: Error) -> Bool {
    let text = error.localizedDescription.lowercased()
    return text.contains("not yet") || text.contains("unknown method")
}
