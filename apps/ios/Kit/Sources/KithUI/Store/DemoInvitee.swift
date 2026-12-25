#if DEBUG
import KithKit
import Foundation
import SwiftUI

/// The `invitee-crew` and `invitee-you` demos: Jasmine, invited into Kai's Kith. Kai shared five agents with her
/// (four as member, whos-kai as guest) and she is in one group. She owns no computer.
extension DemoScreens {
    /// (`asks-invitee` is the same invited person, on her Feed with the one ask that names her.)
    public static var isInvitee: Bool { name?.hasPrefix("invitee-") == true || name == "asks-invitee" || name == "task-invitee" || isReplyMemberGroup || isCatchUp }

    /// The invited person's chat with Kai, who invited her: a pinned row of her Crew.
    public static var inviteeKaiChat: PersonChatRow {
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        return PersonChatRow(contactId: "kai", name: "Kai", line: "Can you look at the 5 Dec demo?", failed: false, at: now - 20 * 60_000,
                             unread: 0, removed: false, pinned: true, hasMessages: true)
    }
}

extension DemoScreens {
    /// What `myUsage` says for her shared agents: $0 of $20 on each, as the spec has it.
    static func inviteeUsage(_ agent: String) -> HostContract.MyUsageAgent {
        HostContract.MyUsageAgent(agent: agent, name: agent, spentCents: 0, limitCents: 2000)
    }
}

/// `-kithDemoScreens invitee-agent`: her shared agent's page (designer) over the invitee demo computer.
public struct DemoInviteeAgentSheet: View {
    let store: BotStore
    public init(store: BotStore) { self.store = store }

    public var body: some View {
        BotDetailsView(botId: "designer", request: DetailsRequest(), call: CallAction(blocked: nil) {})
            .environment(store)
            .tint(Palette.accent)
    }
}

extension AccountStore {
    @MainActor
    static func seedInvitee(_ accounts: AccountStore, _ store: BotStore, now: Int64) {
        func decode<T: Decodable>(_ json: [String: Any]) -> T? {
            (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
        }
        accounts.demoMarkMember(store.computer.id)
        let shared: [(id: String, name: String, role: String, avatar: String, line: String, color: String?)] = [
            ("designer", "Designer", "member", "crew:designer", "Designs screens and pages", nil),
            ("product-lead", "Product lead", "member", "crew:house", "Keeps the product plan and backlog", nil),
            ("sound", "Sound", "member", "crew:image", "Music, sound effects and voice", nil),
            ("video", "Video", "member", "crew:video", "Makes and edits videos", "kith:cyan"),
            ("whos-kai", "Who's Kai", "guest", "crew:house", "Answers questions about Kai", nil),
        ]
        store.hello = decode([
            "hostId": "kai-mac", "name": "Kai's Mac", "version": "0.1.0", "os": "macOS", "rev": 1,
            "grantedAgents": shared.map { ["agent": $0.id, "name": $0.name, "role": $0.role] },
        ])
        store.bots = [:]
        for (i, agent) in shared.enumerated() {
            var json: [String: Any] = [
                "id": agent.id, "name": agent.name, "kind": "agent", "rev": 1, "status": "idle", "unread": 0, "members": [String](),
                "pinned": false, "lastAt": now - Int64(i + 1) * 3_600_000, "avatarSource": agent.avatar, "hqAgent": agent.id, "description": agent.line,
            ]
            if let color = agent.color { json["avatarColor"] = color }
            if let bot: Bot = decode(json) { store.bots[agent.id] = bot }
        }
        let group: [String: Any] = [
            "id": "demo", "name": "5 Dec demo", "kind": "group", "rev": 1, "status": "needsInput", "unread": 1, "pinned": true,
            "members": ["designer", "product-lead"], "lastAt": now - 5 * 60_000, "avatarSource": "auto",
            "lastMessage": "Designer: which cut do you want first?",
        ]
        if let bot: Bot = decode(group) { store.bots["demo"] = bot }
        // The host names a room's agents with `agentList`; the ids alone would show as "designer, product-lead".
        store.myRooms["demo"] = HostContract.MyRoom(
            id: "demo", name: "5 Dec demo", agents: ["designer", "product-lead"],
            agentList: [HostContract.MyRoomAgent(id: "designer", name: "Designer"), HostContract.MyRoomAgent(id: "product-lead", name: "Product lead")],
            ownerName: "Kai", stay: 1)
        // An open question for her, so the group's pin shows a badge.
        let ask: [String: Any] = [
            "id": "ask1", "seq": 1, "botId": "demo", "rev": 1, "kind": "permission", "turn": 1, "createdAt": now - 5 * 60_000, "updatedAt": now - 5 * 60_000,
            "data": ["title": "Which cut do you want first?", "toolKind": "other", "status": "pending",
                     "options": [["optionId": "o1", "name": "Short", "kind": "allow_once"], ["optionId": "o2", "name": "Long", "kind": "reject_once"]]],
        ]
        // `asks-invitee`: the one ask that names her is her own agent's Access card (a question would not be in the ring).
        let feedAsk: [String: Any] = DemoScreens.name == "asks-invitee" ? [
            "id": "ask-v1", "seq": 1, "botId": "video", "rev": 1, "kind": "permission", "turn": 1, "createdAt": now - 2 * 60_000, "updatedAt": now - 2 * 60_000,
            "data": ["card": "account", "agent": "video", "status": "pending", "canAnswer": true,
                     "options": [["optionId": "deny", "name": "Not now", "kind": "reject_once"]],
                     "accounts": [["profile": "google/jasmine", "account": "jasmine", "agents": ["video"]]],
                     "secret": ["service": "google", "vars": ["GOOGLE_TOKEN"], "purpose": "To put the Tokyo trip flights on your calendar.",
                                "replaces": false, "state": "pending"]],
        ] : [
            "id": "ask1", "seq": 1, "botId": "demo", "rev": 1, "kind": "permission", "turn": 1, "createdAt": now - 2 * 60_000, "updatedAt": now - 2 * 60_000,
            "data": ["title": "Subtitles: Chinese only, or Chinese and English?", "toolKind": "other", "toolName": "AskUserQuestion", "agent": "video", "status": "pending", "canAnswer": true,
                     "options": [["optionId": "o1", "name": "中文", "kind": "allow_once"], ["optionId": "o2", "name": "中文 + English", "kind": "reject_once"]]],
        ]
        if let entry: Entry = decode(ask) { store.entries["demo"] = [entry] }
        // Her Feed, as `memberFeed` answers it: the ask that names her, then the posts of chats she is in.
        func post(_ id: String, _ agent: String, _ title: String, _ line: String, minutes: Int64) -> HostContract.MemberPost? {
            decode(["id": id, "rev": 1, "agent": agent, "kind": "page", "title": title, "line": line, "factAt": now - minutes * 60_000,
                    "updatedAt": now - minutes * 60_000, "source": ["chat": "demo", "entry": "e-\(id)"]])
        }
        store.feed.seedMember(
            posts: [post("m1", "video", "The 30 s LinkedIn cut is ready", "It ends on the dashboard, then the report download.", minutes: 3),
                    post("m2", "coder", "PDF export is on demo", "HR → Reports → Download PDF.", minutes: 40)].compactMap { $0 },
            asks: [decode(feedAsk) as Entry?].compactMap { $0 })
        // Her Work, as `memberWork` answers it: Jasmine's case, each source its own topics.
        func topic(_ id: String, _ title: String, _ line: String, open: (String, String), minutes: Int64, waiting: String? = nil, agents: [String]) -> HostContract.MemberWorkTopic {
            HostContract.MemberWorkTopic(id: id, title: title, line: line, open: HostContract.MemberWorkOpen(kind: open.0, id: open.1),
                                         updatedAt: now - minutes * 60_000, waitingOn: waiting, ownerName: waiting == "owner" ? "Kai" : nil, agents: agents)
        }
        // `invitee-work-empty` and `invitee-work-unreachable` are the other two states of the same screen.
        if DemoScreens.name == "invitee-work-empty" {
            store.memberWork.seed([])
        } else if DemoScreens.name == "invitee-work-unreachable" {
            store.memberWork.seedUnreachable()
        } else { store.memberWork.seed([
            topic("t3", "PDF report for welfare committees", "On demo, HR \u{2192} Reports \u{2192} Download PDF.", open: ("chat", "kai"), minutes: 40, agents: ["coder"]),
            topic("t2", "PDF report to production", "Report fix is merged.", open: ("room", "demo"), minutes: 25, waiting: "owner", agents: ["coder"]),
            topic("t1", "30 s LinkedIn cut", "Subtitles", open: ("room", "demo"), minutes: 2, waiting: "you", agents: ["video"]),
        ]) }
        if DemoScreens.name == "task-invitee" { seedTaskChat(store, now: now, asked: true) }
        if DemoScreens.isInviteeGroup { seedInviteeGroup(store, now: now) }
        if DemoScreens.isCatchUp { seedCatchUp(store, now: now) }
        if DemoScreens.isReplyMemberGroup { seedReplyMemberGroup(store, now: now) }
        if DemoScreens.isInviteeWelcome { seedInviteeWelcome(store) }
        store.connection = .online
        store.caughtUp = true
    }
}
#endif
