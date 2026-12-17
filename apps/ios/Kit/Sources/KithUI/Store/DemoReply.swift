#if DEBUG
import KithKit
import Foundation

/// The `reply-*` demos: how Reply looks (they shot the before pictures too).
/// `reply-agent-composer` / `reply-agent-sent`: a 1:1 agent chat with Reply picked on an agent message, and after it went out.
/// `reply-group-*`: the same in an agent group. `reply-member-group-*`: in an invitee's group, where the @tag chip sits under
/// the quote card. `reply-agent-sent-long`: the sent reply to a long markdown message, long itself, in Gist mode (the fold
/// counts what was typed, not the quote). `reply-person-*` (a person-to-person chat) have their own store in PersonChatDemo.swift.
/// The long-press menu is a system context menu that launch arguments cannot open, and the Feed's inline reply bar has no
/// screen in the app today, so neither has a mode.
extension DemoScreens {
    public static var isReply: Bool { name?.hasPrefix("reply-") == true }
    static var isReplyMemberGroup: Bool { name?.hasPrefix("reply-member-group") == true }
    static var isReplyGroup: Bool { name?.hasPrefix("reply-group") == true }
    /// The shots taken after the reply went out: its quote is part of the message, not over the box.
    static var isReplySent: Bool { name?.hasSuffix("-sent") == true || isReplyLong }
    static var isReplyLong: Bool { name == "reply-agent-sent-long" }
    public static let replyGroupId = "launch"
}

extension AccountStore {
    /// The chat the `reply-agent-*` and `reply-group-*` demos open (the member group has its own, see `seedReplyMemberGroup`).
    @MainActor
    static func seedReply(_ store: BotStore, now: Int64) {
        let group = DemoScreens.isReplyGroup
        let id = group ? DemoScreens.replyGroupId : DemoScreens.chatBotId
        let json: [String: Any] = group
            ? ["id": id, "name": "Launch page", "kind": "group", "rev": 1, "status": "idle", "unread": 0, "pinned": false,
               "members": ["ada", "remy"], "lastAt": now - 2 * 60_000, "avatarSource": "auto"]
            : ["id": id, "name": "Coder", "kind": "agent", "hqAgent": id, "rev": 1, "status": "idle", "unread": 0, "members": [String](),
               "pinned": false, "lastAt": now - 2 * 60_000, "avatarColor": "kith:sky", "backend": "claude", "cwd": "/Users/kai/kith"]
        if let bot = decode(Bot.self, json) { store.bots[id] = bot }

        var seq: Int64 = 0
        func entry(_ kind: String, ago: Int64, data: [String: Any]) -> Entry? {
            seq += 1
            return decode(Entry.self, ["id": "rp\(seq)", "seq": seq, "botId": id, "rev": seq, "kind": kind, "turn": seq, "data": data,
                                       "createdAt": now - ago * 60_000, "updatedAt": now - ago * 60_000])
        }
        func person(_ text: String, ago: Int64) -> Entry? { entry("user", ago: ago, data: ["text": text, "status": "sent"]) }
        func agent(_ by: String?, _ text: String, ago: Int64) -> Entry? {
            var data: [String: Any] = ["text": text, "final": true]
            if let by { data["author"] = by }
            return entry("agent", ago: ago, data: data)
        }
        let list: [Entry?]
        let quoted: Entry?
        let sentText: String
        let answer: String
        if group {
            let first = person("Plan the launch page hero. @Ada the layout, @Remy what it costs to build.", ago: 20)
            let layout = agent("ada", "Sky at the top, the crew walking in from the right, one line: \"Your crew, on your phone and Mac.\"", ago: 19)
            quoted = agent("remy", "The walk-in is a Lottie we already have. About two hours with the sky crop.", ago: 18)
            list = [first, layout, quoted]
            sentText = "@Remy can mobile get a still image instead?"
            answer = "Yes. A still PNG for mobile is 20 minutes more."
        } else {
            let first = person("Why was the nightly backup so slow?", ago: 12)
            let cause = agent(nil, "It ran while the photo sync held the disk, so both slowed down. Moving the backup to 3 am avoids the overlap.", ago: 10)
            let go = person("Do that, and tell me when it is done.", ago: 8)
            quoted = DemoScreens.isReplyLong
                ? agent(nil, "## Plan\n1. Move the backup to 3 am, after the photo sync ends.\n2. Keep the log for a week.\n3. Check tomorrow that it finished faster.", ago: 6)
                : agent(nil, "Done. The backup now starts at 3 am. I will check tomorrow that it finished faster.", ago: 6)
            list = [first, cause, go, quoted]
            sentText = DemoScreens.isReplyLong
                ? "Great, thanks. Three things:\n- keep the old time as a fallback\n- email me the size of both runs\n- tell me if the photo sync ever overlaps again\nNo rush on any of it."
                : "Great, thanks. Can you keep the old time as a fallback?"
            answer = "Yes. If the 3 am run fails, the old 1 am slot runs once as a fallback."
        }
        finishReply(store, id: id, list: list, quoted: quoted,
                    sent: person(ReplyQuote.compose(quote: quoted.flatMap(ReplyQuote.line(of:)), text: sentText), ago: 3),
                    answer: agent(group ? "remy" : nil, answer, ago: 2))
    }

    /// `reply-member-group-*`: Jasmine's group with Kai's agents; the box also shows who the message goes to.
    @MainActor
    static func seedReplyMemberGroup(_ store: BotStore, now: Int64) {
        seedInviteeGroup(store, now: now)
        let id = DemoScreens.inviteeGroupId
        var seq: Int64 = 0
        func entry(_ kind: String, ago: Int64, data: [String: Any]) -> Entry? {
            seq += 1
            return decode(Entry.self, ["id": "rm\(seq)", "seq": seq, "botId": id, "rev": seq, "kind": kind, "turn": seq, "data": data,
                                       "createdAt": now - ago * 60_000, "updatedAt": now - ago * 60_000])
        }
        func hers(_ text: String, ago: Int64) -> Entry? { entry("user", ago: ago, data: ["text": text, "clientNonce": "rn\(seq + 1)", "status": "sent"]) }
        let ask = hers("@video can you cut the expo film to 30 s for LinkedIn, ending on the new PDF report?", ago: 9)
        let quoted = entry("agent", ago: 7, data: ["text": "Here's a 30 s cut. It ends on the dashboard, then the report download.", "final": true, "author": "video"])
        let sentText = "@video can the cut have English subtitles too?"
        finishReply(store, id: id, list: [ask, quoted], quoted: quoted,
                    sent: hers(ReplyQuote.compose(quote: quoted.flatMap(ReplyQuote.line(of:)), text: sentText), ago: 3),
                    answer: entry("agent", ago: 2, data: ["text": "Yes. The English subtitles sit under the Chinese ones.", "final": true, "author": "video"]))
    }

    /// The composer shot has the quote over the box; the sent shot has it inside the message, then the answer.
    @MainActor
    private static func finishReply(_ store: BotStore, id: String, list: [Entry?], quoted: Entry?, sent: Entry?, answer: Entry?) {
        if DemoScreens.isReplySent {
            store.entries[id] = (list + [sent, answer]).compactMap { $0 }
        } else {
            store.entries[id] = list.compactMap { $0 }
            store.replyQuotes[id] = quoted
        }
        store.historyComplete.insert(id)
        store.setComposerDraft("", for: id)
    }

    private static func decode<T: Decodable>(_ type: T.Type, _ json: [String: Any]) -> T? {
        (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
    }
}
#endif
