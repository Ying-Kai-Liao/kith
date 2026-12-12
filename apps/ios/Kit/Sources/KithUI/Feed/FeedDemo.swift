#if DEBUG
import KithKit
import SwiftUI

/// A fake computer for previews and screenshots: invented posts, never anyone's real messages.
public final class FeedDemoHost: FeedHost, @unchecked Sendable {
    public var posts: [HostContract.Post]
    public var stories: [HostContract.Story]
    public init(posts: [HostContract.Post] = FeedDemo.posts(), stories: [HostContract.Story] = FeedDemo.stories()) {
        self.posts = posts
        self.stories = stories
    }

    public func feed(before: Int64?, limit: Int64?) async throws -> HostContract.Feed { .init(posts: posts) }
    public func likePost(id: String, liked: Bool) async throws -> HostContract.Post {
        throw NSError(domain: "demo", code: 1, userInfo: [NSLocalizedDescriptionKey: "not yet"])
    }
    public func hidePost(id: String, hidden: Bool) async throws -> HostContract.Post { posts[0] }
    public func stories() async throws -> [HostContract.Story] { stories }
    public func feedRoute(text: String) async throws -> HostContract.FeedRoute {
        throw NSError(domain: "demo", code: 2, userInfo: [NSLocalizedDescriptionKey: "not yet"])
    }
    /// `-kithDemoScreens asks-empty`: nothing waiting, so no ring.
    public func feedAsks() async throws -> FeedAsksAnswer { .init(asks: DemoScreens.name == "asks-empty" ? [] : FeedDemo.asks(), rev: 100, more: 0) }
    public func sendText(botId: String, threadId: String?, text: String, clientNonce: String) async throws {}
    /// A real PNG for every page picture but the post that stands for an old host (its read fails).
    public func shotBytes(entryId: String, file: SharedFile) async -> Data? {
        entryId == "e-\(FeedDemo.failingShotPost)" ? nil : FeedDemo.shotPNG
    }
}

public enum FeedDemo {
    static let now = Int64(Date().timeIntervalSince1970 * 1000)
    /// The demo page post whose picture read fails, so the card shows its plain title card.
    static let failingShotPost = "p9"

    /// A 720x420 picture standing in for a host-shot page: a tinted header, a heading bar and lines of text.
    static let shotPNG: Data = {
        let size = CGSize(width: 720, height: 420)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: size, format: format).pngData { ctx in
            UIColor(white: 0.98, alpha: 1).setFill()
            ctx.fill(CGRect(origin: .zero, size: size))
            UIColor(red: 0.18, green: 0.45, blue: 0.62, alpha: 1).setFill()
            ctx.fill(CGRect(x: 0, y: 0, width: 720, height: 90))
            UIColor(white: 0.2, alpha: 1).setFill()
            ctx.fill(CGRect(x: 40, y: 130, width: 340, height: 22))
            UIColor(white: 0.75, alpha: 1).setFill()
            for row in 0..<5 { ctx.fill(CGRect(x: 40, y: 180 + row * 36, width: row % 2 == 0 ? 640 : 520, height: 14)) }
        }
    }()

    static func bot(_ id: String, _ name: String, color: String, group: [String] = []) -> Bot {
        var json: [String: Any] = ["id": id, "name": name, "kind": group.isEmpty ? "agent" : "group", "rev": 1, "status": "idle",
                                   "unread": 0, "members": group, "pinned": false, "lastAt": now, "avatarColor": color]
        if group.isEmpty { json["hqAgent"] = id }
        return try! JSONDecoder().decode(Bot.self, from: JSONSerialization.data(withJSONObject: json))
    }

    public static let bots = [bot("mira", "Mira", color: "kith:violet"), bot("otto", "Otto", color: "kith:teal"),
                              bot("juno", "Juno", color: "kith:sun"), bot("main", "Main", color: "kith:sky"), bot("coder", "Coder", color: "kith:sky"),
                              bot("crew", "Studio", color: "", group: ["mira", "otto"])]

    static func post(_ id: String, _ agent: String, _ kind: String, _ title: String, _ line: String, minutes: Int64,
                     attachment: HostContract.JSONValue? = nil, items: [HostContract.JSONValue] = [], streak: Int64 = 0,
                     chat: String? = nil, liked: Bool = false, entry: String? = nil) -> HostContract.Post {
        let at = now - minutes * 60_000
        return .init(id: id, rev: 1, agent: agent, kind: kind, title: title, line: line, attachment: attachment, items: items,
                     factAt: at, streak: streak, source: .init(chat: chat ?? agent, thread: nil, entry: entry ?? "e-\(id)"), by: "agent",
                     createdAt: at, updatedAt: at, liked: liked, hidden: false)
    }

    public static func posts() -> [HostContract.Post] {
        func meta(_ name: String) -> HostContract.JSONValue {
            .object(["id": .string(UUID().uuidString), "name": .string(name), "size": .int(48_200), "sha256": .string((UUID().uuidString + UUID().uuidString).replacingOccurrences(of: "-", with: "").lowercased().prefix(64).description)])
        }
        func page(_ name: String, shot: Bool) -> HostContract.JSONValue {
            .object(["type": .string("page"), "file": meta(name), "shot": shot ? meta("shot.png") : .null, "version": .string("v1")])
        }
        let list = meta("packing-list.pdf")
        // The page screens put the post they show first, where the screenshot sees it.
        let pages: [HostContract.Post]
        switch DemoScreens.name {
        case "feed-page-noshot": pages = [post("p8", "mira", "page", "Tide chart for the week", "No picture yet.", minutes: 3, attachment: page("tide-chart.html", shot: false), chat: "crew")]
        case "feed-page-failed": pages = [post(failingShotPost, "mira", "page", "Tide chart for the week", "The picture would not load.", minutes: 3, attachment: page("tide-chart.html", shot: true), chat: "crew")]
        case "feed-page": pages = [post("p4", "mira", "page", "Tide chart for the week", "A page with the sailing windows.", minutes: 3, attachment: page("tide-chart.html", shot: true), chat: "crew")]
        // The post a tap opens: its chat is the demo account's "coder" chat, which holds `DemoScreens.feedTargetEntry`.
        case "feed-open-message", "feed-message-gone":
            pages = [post("p10", "coder", "update", "Nightly backup", "Done: 214 files, 3.1 GB, no errors.", minutes: 12, chat: DemoScreens.chatBotId,
                          entry: DemoScreens.name == "feed-message-gone" ? "removed-entry" : DemoScreens.feedTargetEntry)]
        // A post from a topic room: a tap opens that room on the message.
        case "feed-open-room":
            pages = [post("p12", "coder", "update", "Migrations run once", "The lock is taken before the first file.", minutes: 66, chat: DemoTopics.agents,
                          entry: DemoTopics.feedTargetEntry)]
        // Links in a line (one marked, one bare) and the link card of a claude.ai artifact.
        case "feed-link":
            pages = [post("p11", "mira", "update", "Trip plan is ready",
                          "Read the [packing notes](https://www.example.com/trip/packing) or the long version at https://www.example.com/trip/2026/summer/itinerary-and-bookings.",
                          minutes: 3, attachment: .object(["type": .string("link"), "url": .string("https://claude.ai/public/artifacts/7d1f3c52-trip-plan")]))]
        // A daily-news stack: one rows block, the way the host holds it to the Feed place.
        case "feed-blocks":
            func row(_ title: String, _ sub: String, _ source: String, _ url: String?) -> HostContract.JSONValue {
                var o: [String: HostContract.JSONValue] = ["title": .string(title), "sub": .string(sub), "trail": .string(source)]
                if let url { o["open"] = .object(["to": .string("url"), "href": .string(url)]) }
                return .object(o)
            }
            let news: [HostContract.JSONValue] = [
                row("Harbour board approves the new ferry timetable", "Evening sailings return from March.", "Harbour Times · harbourtimes.example", "https://harbourtimes.example/ferry"),
                row("Tide tables move to a shared calendar that every crew skipper can subscribe to, with alerts for the early starts", "Skippers can subscribe by crew.", "Sailing Weekly · sailingweekly.example", "https://sailingweekly.example/tides"),
                row("Small boats: a safer way to reef", "Three steps, one photo each.", "Boat Notes · boatnotes.example", "https://boatnotes.example/reef"),
                row("Marina fees stay flat for a second year", "The council voted on Tuesday.", "Local News · localnews.example", "https://localnews.example/marina"),
            ]
            let block: HostContract.JSONValue = .object(["id": .string("news"), "type": .string("rows"), "fallback": .string("Four stories"), "items": .array(news)])
            pages = [post("p12", "mira", "update", "Morning news", "Four stories for your sailing crew.", minutes: 3,
                          attachment: .object(["type": .string("blocks"), "blocks": .array([block]), "twin": .string("Four stories")]))]
        default: pages = []
        }
        let rest = [
            post("p1", "otto", "merges", "Otto merged 4 today", "Docs and two small fixes went in.", minutes: 4,
                 items: ["#412 Fix the harbour map zoom", "#413 Trim the intro copy", "#414 Update the tide table", "#415 Rename the footer"].enumerated().map {
                     .object(["id": .string("studio#\(412 + $0.offset)"), "title": .string(String($0.element.dropFirst(5)))])
                 }),
            post("p2", "mira", "number", "Sign-ups this week", "Up on last week.", minutes: 25,
                 attachment: .object(["type": .string("number"), "value": .int(128), "unit": .string("people"), "delta": .int(14)]), liked: true),
            post("p3", "juno", "failing", "Nightly backup", "The disk was full again.", minutes: 70,
                 items: [.object(["id": .string("r3"), "at": .int(now - 70 * 60_000), "ok": .bool(false)]),
                         .object(["id": .string("r2"), "at": .int(now - 26 * 3_600_000), "ok": .bool(false)]),
                         .object(["id": .string("r1"), "at": .int(now - 50 * 3_600_000), "ok": .bool(false)])], streak: 3),
            post("p4", "mira", "page", "Tide chart for the week", "A page with the sailing windows.", minutes: 130,
                 attachment: page("tide-chart.html", shot: true), chat: "crew"),
            post("p8b", "otto", "page", "Harbour notes", "Shot not taken yet.", minutes: 200, attachment: page("harbour-notes.html", shot: false)),
            post(failingShotPost, "juno", "page", "Mooring map", "An older computer, no picture.", minutes: 250, attachment: page("mooring-map.html", shot: true)),
            post("p5", "otto", "file", "Packing list", "One file, ready to print.", minutes: 300,
                 attachment: .object(["type": .string("file"), "file": list])),
            post("p6", "juno", "yourTurn", "Pick a lamp for the hallway", "Two options are waiting.", minutes: 600),
            post("p7", "main", "mystery", "Something new", "A kind this app does not know shows plainly.", minutes: 900,
                 attachment: .object(["type": .string("hologram")])),
        ]
        return pages + rest.filter { r in !pages.contains { $0.id == r.id } }
    }

    public static func stories() -> [HostContract.Story] {
        [.init(chat: "mira", agent: "mira", lastAt: now - 600_000, lastEntryId: "e1", unread: 2),
         .init(chat: "otto", agent: "otto", lastAt: now - 3_600_000, lastEntryId: "e2", unread: 0),
         .init(chat: "juno", agent: "juno", lastAt: now - 9_000_000, lastEntryId: "e3", unread: 1)]
    }

    /// Invented asks for the "your turn" section: a plain card, one with more answers than two, a key.
    public static func asks() -> [Entry] {
        func ask(_ id: String, chat: String, ago: Int64, data: [String: Any]) -> Entry? {
            let json: [String: Any] = ["id": id, "seq": ago, "botId": chat, "rev": 10, "kind": "permission", "turn": 1,
                                       "data": data.merging(["status": "pending"]) { a, _ in a },
                                       "createdAt": now - ago * 60_000, "updatedAt": now - ago * 60_000]
            return (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(Entry.self, from: $0) }
        }
        func option(_ id: String, _ name: String, _ kind: String) -> [String: Any] { ["optionId": id, "name": name, "kind": kind] }
        return [
            ask("ask-1", chat: "otto", ago: 14, data: ["title": "git push origin main", "toolKind": "execute",
                "options": [option("o1", "Allow once", "allow_once"), option("o2", "Deny", "reject_once")]]),
            ask("ask-2", chat: "juno", ago: 9, data: ["card": "account", "agent": "juno",
                "options": [option("deny", "Not now", "reject_once")],
                "accounts": [["profile": "notion/kai", "account": "kai", "agents": ["juno"]]],
                "secret": ["service": "notion", "vars": ["NOTION_TOKEN"], "purpose": "Read the design notes in your library.",
                           "replaces": false, "state": "pending"]]),
            ask("ask-3", chat: "mira", ago: 5, data: ["card": "key", "agent": "mira", "secret": ["service": "github", "vars": ["GITHUB_TOKEN"]]]),
        ].compactMap { $0 } + (DemoScreens.name == "asks-invite" ? [ask("ask-4", chat: "juno", ago: 3, data: [
            "title": "Jasmine asks to let in Ben", "personName": "Jasmine", "toolKind": "roomInvite", "approver": "owner", "canAnswer": true,
            "detail": "Ben (new person) joins 5 Dec demo \u{00B7} can use Video here, up to $10 a month, and nowhere else.",
            "roomInvite": ["room": "demo", "name": "Ben", "contact": "ben@studio.example", "agents": ["video"]],
            "options": [option("allow", "Let Ben in", "roomInvite"), option("notnow", "Not now", "roomInvite")]])].compactMap { $0 } : [])
    }

    @MainActor
    public static func make(host: FeedDemoHost = FeedDemoHost()) -> (feed: FeedStore, composer: FeedComposer, asks: FeedAskSource) {
        let feed = FeedStore(host: { host }, chats: { bots })
        let composer = FeedComposer(host: { host }, chats: { bots }, startChat: { id in bots.first { $0.id == id }! })
        // An answer closes the card, as the host's entry event would.
        let asks = FeedAskSource(id: "demo", hostName: "Studio Mac", feed: feed,
                                 bots: { Dictionary(uniqueKeysWithValues: bots.map { ($0.id, $0) }) }, respond: { entry, _ in
            var closed = entry
            // Above the demo list's rev (100), or the store takes the close for a stale event.
            closed.rev = max(entry.rev, 100) + 1
            closed.data.status = "answered"
            feed.askEvent(closed)
        })
        return (feed, composer, asks)
    }
}

private struct FeedPreviewHost: View {
    let parts = FeedDemo.make()
    var body: some View {
        NavigationStack { FeedView(feed: parts.feed, composer: parts.composer, asks: [parts.asks]) { _, _, _, _ in } }
    }
}

#Preview("Feed, light") { FeedPreviewHost().preferredColorScheme(.light) }
#Preview("Feed, dark") { FeedPreviewHost().preferredColorScheme(.dark) }
#endif
