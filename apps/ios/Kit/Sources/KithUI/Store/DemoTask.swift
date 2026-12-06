#if DEBUG
import KithKit
import Foundation

/// The `task-owner`, `task-owner-open` and `task-invitee` demos: one escape card (video asking for Kai's Music folder for
/// Ben's reel), in Kai's chat with video and in Ben's.
extension DemoScreens {
    public static var isTask: Bool { name?.hasPrefix("task-") == true }
}

extension AccountStore {
    /// An invitee's run asking past its folders (host `cards/access.rs` entry_view): the owner's card with the host's
    /// option names, or the same card as the asker sees it (`asked`): no detail, and the waiting line in place of the buttons.
    static func escapeCard(asked: Bool) -> [String: Any] {
        var data: [String: Any] = [
            "title": "video asks for your Music folder for Ben's reel", "barTitle": "Music folder for Ben",
            "toolKind": "other", "status": "pending", "approver": "owner",
            "agent": "video", "person": "ben", "personName": "Ben", "canAnswer": !asked,
            "options": [["optionId": "task", "name": "For this task", "kind": "allow_once"],
                        ["optionId": "always", "name": "Always for Ben", "kind": "allow_always"],
                        ["optionId": "deny", "name": "Not now", "kind": "reject_once"]],
        ]
        if asked {
            data["waitingLine"] = "Waiting on Kai \u{00B7} Music folder"
        } else {
            data["detail"] = "read /Users/kai/Music\n\nWhy: Ben's reel needs a track.\n\nFor this task: video can read Music for Ben's reel, up to 24 hours. Always for Ben: whenever Ben asks video, until you take it away."
        }
        return data
    }

    /// The video chat with the card in it. The owner's own store gets the bot too; the invitee's already has it shared.
    @MainActor
    static func seedTaskChat(_ store: BotStore, now: Int64, asked: Bool) {
        let id = "video", minute: Int64 = 60_000
        func decode<T: Decodable>(_ json: [String: Any]) -> T? {
            (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
        }
        if !asked, let video: Bot = decode([
            "id": id, "name": "Video", "kind": "agent", "hqAgent": id, "rev": 1, "status": "needsInput", "unread": 0, "members": [String](),
            "pinned": false, "lastAt": now - 2 * minute, "avatarSource": "crew:video", "avatarColor": "kith:cyan", "backend": "claude",
        ]) { store.bots[id] = video }
        var seq = 0
        func entry(_ kind: String, ago: Int64, data: [String: Any]) -> Entry? {
            seq += 1
            return decode(["id": "t\(seq)", "seq": seq, "botId": id, "rev": seq, "kind": kind, "turn": 1, "data": data,
                           "createdAt": now - ago * minute, "updatedAt": now - ago * minute])
        }
        let said = asked ? "Kai's music folder isn't shared with you, so I asked him."
                         : "Ben's reel needs a track from your Music folder, so I asked you."
        store.entries[id] = [
            entry("agent", ago: 3, data: ["text": said, "final": true]),
            entry("permission", ago: 2, data: escapeCard(asked: asked)),
        ].compactMap { $0 }
        store.historyComplete.insert(id)
    }
}
#endif
