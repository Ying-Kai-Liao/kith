import Foundation
import Testing
@testable import KithKit

private func memberPost(_ id: String, agent: String = "video", at: Int64) -> HostContract.MemberPost {
    HostContract.MemberPost(id: id, rev: 1, agent: agent, kind: "page", title: "t-\(id)", line: "", factAt: at, updatedAt: at,
                            source: .init(chat: "demo", entry: "e"))
}

private func ownerPost(_ id: String, at: Int64) -> HostContract.Post {
    HostContract.Post(id: id, rev: 1, agent: "mira", kind: "number", title: "o-\(id)", line: "", items: [], factAt: at, streak: 0,
                      source: .init(chat: "mira"), by: "agent", createdAt: at, updatedAt: at, liked: false, hidden: false)
}

private func ask(_ id: String, canAnswer: Bool? = nil, status: String = "pending") throws -> Entry {
    var data: [String: Any] = ["title": "Which?", "toolKind": "other", "status": status]
    if let canAnswer { data["canAnswer"] = canAnswer }
    let json: [String: Any] = ["id": id, "seq": 1, "botId": "demo", "rev": 1, "kind": "permission", "turn": 1, "createdAt": 1, "updatedAt": 1, "data": data]
    return try JSONDecoder().decode(Entry.self, from: JSONSerialization.data(withJSONObject: json))
}

private final class MemberHost: FeedHost, @unchecked Sendable {
    var feed: MemberFeedAnswer?
    var calls = 0
    func memberFeed(before: Int64?, limit: Int64?) async throws -> MemberFeedAnswer {
        calls += 1
        guard let feed else { throw NSError(domain: "t", code: 1, userInfo: [NSLocalizedDescriptionKey: "unknown method"]) }
        return feed
    }
    func feed(before: Int64?, limit: Int64?) async throws -> HostContract.Feed { throw NSError(domain: "t", code: 2) }
    func likePost(id: String, liked: Bool) async throws -> HostContract.Post { throw NSError(domain: "t", code: 2) }
    func hidePost(id: String, hidden: Bool) async throws -> HostContract.Post { throw NSError(domain: "t", code: 2) }
    func stories() async throws -> [HostContract.Story] { [] }
    func feedRoute(text: String) async throws -> HostContract.FeedRoute { throw NSError(domain: "t", code: 2) }
    func feedAsks() async throws -> FeedAsksAnswer { throw NSError(domain: "t", code: 2) }
    func sendText(botId: String, threadId: String?, text: String, clientNonce: String) async throws {}
    func shotBytes(entryId: String, file: SharedFile) async -> Data? { nil }
}

@Test func ownedAndMemberPostsMergeByTimeNewestFirst() {
    let member = [MemberFeedPost(computer: "c2", owner: "Kai", post: memberPost("m1", at: 30), shared: true)]
    let merged = MemberFeed.merge(owned: [ownerPost("o1", at: 10), ownerPost("o2", at: 40)], member: member)
    #expect(merged.map(\.id) == ["o2", "c2/m1", "o1"])
}

@Test func anAgentNotSharedWithHerIsLabelledWithItsOwner() {
    #expect(MemberFeed.label(agent: "coder", owner: "Kai", shared: false) == "coder \u{00B7} Kai's")
    #expect(MemberFeed.label(agent: "video", owner: "Kai", shared: true) == "video")
    #expect(MemberFeed.label(agent: "coder", owner: "James", shared: false) == "coder \u{00B7} James'")
}

@Test func aPostIsSharedWhenHerGrantsNameItsAgent() {
    let granted = [GrantedAgent(agent: "video", name: "Video", role: .member)]
    let posts = MemberFeed.posts([memberPost("a", agent: "video", at: 1), memberPost("b", agent: "coder", at: 2)], computer: "c", owner: "Kai", granted: granted)
    #expect(posts.map(\.shared) == [true, false])
}

@Test func theUsageLineReadsSpentOfLimit() {
    let row = HostContract.MyUsageAgent(agent: "designer", name: "Designer", spentCents: 0, limitCents: 2000)
    let line = SharedAgentGlance.usage(row, owner: "Kai")
    #expect(line?.title == "$0 of $20")
    #expect(line?.detail == "Your use this month \u{00B7} on Kai's account")
    #expect(SharedAgentGlance.usage(.init(agent: "d", name: "D", spentCents: 350, limitCents: 2000), owner: "Kai")?.title == "$3.50 of $20")
}

@Test func theUsageLineSaysLimitUnknownAndStaysOutWithoutAnAnswer() {
    #expect(SharedAgentGlance.usage(.init(agent: "d", name: "D", spentCents: 100, limitUnknown: true), owner: "Kai")?.title == "$1 \u{00B7} Limit unknown")
    #expect(SharedAgentGlance.usage(.init(agent: "d", name: "D", limitUnknown: true), owner: "Kai")?.title == "Limit unknown")
    #expect(SharedAgentGlance.usage(.init(agent: "d", name: "D"), owner: "Kai") == nil)
    #expect(SharedAgentGlance.usage(nil, owner: "Kai") == nil)
}

@Test func theAccessLineNamesWhatSheCanDoAndWhoSetIt() {
    #expect(SharedAgentGlance.access(.member, owner: "Kai")?.title == "Can work")
    #expect(SharedAgentGlance.access(.member, owner: "Kai")?.detail == "Does work for you in what Kai shared \u{00B7} set by Kai")
    #expect(SharedAgentGlance.access(.guest, owner: "Kai")?.detail == "Answers your questions, changes nothing \u{00B7} set by Kai")
    #expect(SharedAgentGlance.access(nil, owner: "Kai") == nil)
}

@MainActor
@Test func loadingTheMemberFeedKeepsPostsNewestFirstAndOnlyAnswerableAsks() async throws {
    let host = MemberHost()
    host.feed = .init(asks: [try ask("a1"), try ask("a2", canAnswer: false), try ask("a3", status: "answered")],
                      posts: [memberPost("m1", at: 10), memberPost("m2", at: 20)])
    let store = FeedStore(host: { host }, chats: { [] })
    await store.loadMember()
    #expect(store.memberPosts.map(\.id) == ["m2", "m1"])
    #expect(store.openAsks.map(\.id) == ["a1"])
    #expect(store.memberLoaded)
}

@MainActor
@Test func aHostWithoutMemberFeedLeavesTheFeedEmptyWithoutAnError() async {
    let host = MemberHost()
    let store = FeedStore(host: { host }, chats: { [] })
    await store.loadMember()
    #expect(store.memberPosts.isEmpty)
    #expect(store.notice == nil)
    #expect(store.memberLoaded)
}

@MainActor
@Test func aMemberAskEventClosesTheAsk() throws {
    let store = FeedStore(host: { nil }, chats: { [] })
    store.memberAskEvent(try ask("a1"))
    #expect(store.openAsks.count == 1)
    store.memberAskEvent(try ask("a1", status: "answered"))
    #expect(store.openAsks.isEmpty)
}
