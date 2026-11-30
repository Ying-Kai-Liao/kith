#if DEBUG
import KithKit
import Foundation

/// The `invitee-crew` and `invitee-you` demos: Jasmine, invited into Kai's Kith. Kai shared five agents with her
/// (four as member, whos-kai as guest) and she is in one group. She owns no computer.
extension DemoScreens {
    public static var isInvitee: Bool { name?.hasPrefix("invitee-") == true }

    /// The invited person's chat with Kai, who invited her: a pinned row of her Crew.
    public static var inviteeKaiChat: PersonChatRow {
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        return PersonChatRow(contactId: "kai", name: "Kai", line: "Can you look at the 5 Dec demo?", failed: false, at: now - 20 * 60_000,
                             unread: 0, removed: false, pinned: true, hasMessages: true)
    }
}

extension AccountStore {
    @MainActor
    static func seedInvitee(_ accounts: AccountStore, _ store: BotStore, now: Int64) {
        func decode<T: Decodable>(_ json: [String: Any]) -> T? {
            (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
        }
        accounts.demoMarkMember(store.computer.id)
        let shared: [(id: String, name: String, role: String, avatar: String)] = [
            ("designer", "Designer", "member", "crew:designer"), ("product-lead", "Product lead", "member", "crew:house"),
            ("sound", "Sound", "member", "crew:image"), ("video", "Video", "member", "crew:image"),
            ("whos-kai", "Who's Kai", "guest", "crew:house"),
        ]
        store.hello = decode([
            "hostId": "kai-mac", "name": "Kai's Mac", "version": "0.1.0", "os": "macOS", "rev": 1,
            "grantedAgents": shared.map { ["agent": $0.id, "name": $0.name, "role": $0.role] },
        ])
        store.bots = [:]
        store.entries = [:]
        for (i, agent) in shared.enumerated() {
            let json: [String: Any] = [
                "id": agent.id, "name": agent.name, "kind": "agent", "rev": 1, "status": "idle", "unread": 0, "members": [String](),
                "pinned": false, "lastAt": now - Int64(i + 1) * 3_600_000, "avatarSource": agent.avatar, "hqAgent": agent.id,
            ]
            if let bot: Bot = decode(json) { store.bots[agent.id] = bot }
        }
        let group: [String: Any] = [
            "id": "demo", "name": "5 Dec demo", "kind": "group", "rev": 1, "status": "needsInput", "unread": 1, "pinned": true,
            "members": ["designer", "product-lead"], "lastAt": now - 5 * 60_000, "avatarSource": "auto",
            "lastMessage": "Designer: which cut do you want first?",
        ]
        if let bot: Bot = decode(group) { store.bots["demo"] = bot }
        store.myRooms["demo"] = HostContract.MyRoom(id: "demo", name: "5 Dec demo", agents: ["designer", "product-lead"], ownerName: "Kai", stay: 1)
        // An open question for her, so the group's pin shows a badge.
        let ask: [String: Any] = [
            "id": "ask1", "seq": 1, "botId": "demo", "rev": 1, "kind": "permission", "turn": 1, "createdAt": now - 5 * 60_000, "updatedAt": now - 5 * 60_000,
            "data": ["title": "Which cut do you want first?", "toolKind": "other", "status": "pending",
                     "options": [["optionId": "o1", "name": "Short", "kind": "allow_once"], ["optionId": "o2", "name": "Long", "kind": "reject_once"]]],
        ]
        if let entry: Entry = decode(ask) { store.entries["demo"] = [entry] }
        store.connection = .online
        store.caughtUp = true
    }
}
#endif
