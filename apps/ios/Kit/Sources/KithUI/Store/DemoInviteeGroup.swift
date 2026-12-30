#if DEBUG
import KithKit
import Foundation

/// The `invitee-group` and `invitee-group-add` demos: Jasmine's group "5 Dec demo" with Kai, coder (Kai's, not shared with
/// her) and video (shared with her), as the designer's prototype draws it (pp_pages.py jasmine(), S['jv:demo'], K['jvadd']).
extension DemoScreens {
    public static var isInviteeGroup: Bool { name?.hasPrefix("invitee-group") == true || isCatchUp }
    public static let inviteeGroupId = "demo"
}

extension AccountStore {
    @MainActor
    static func seedInviteeGroup(_ store: BotStore, now: Int64) {
        func decode<T: Decodable>(_ json: [String: Any]) -> T? {
            (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
        }
        let id = DemoScreens.inviteeGroupId, minute: Int64 = 60_000
        store.myRooms[id] = HostContract.MyRoom(
            id: id, name: "5 Dec demo", agents: ["coder", "video"],
            agentList: [HostContract.MyRoomAgent(id: "coder", name: "Coder"), HostContract.MyRoomAgent(id: "video", name: "Video", addedBy: "you")],
            ownerName: "Kai", stay: 1,
            members: [HostContract.MyRoomMember(name: "Kai", owner: true, you: false), HostContract.MyRoomMember(name: "Jasmine", owner: false, you: true)])
        // Her bots hold only what is shared with her, and no colour is set on them: give the group's agents the colours Feed
        // and Work draw (Video cyan). Coder is Kai's, so it is not added to her list.
        for (agent, color) in [("coder", "kith:sky"), ("video", "kith:cyan")] where store.bots[agent] != nil { store.bots[agent]?.avatarColor = color }
        var seq: Int64 = 0
        func entry(_ kind: String, ago: Int64, data: [String: Any]) -> Entry? {
            seq += 1
            return decode(["id": "g\(seq)", "seq": seq, "botId": id, "rev": seq, "kind": kind, "turn": seq, "data": data,
                           "createdAt": now - ago * minute, "updatedAt": now - ago * minute])
        }
        func hers(_ text: String, ago: Int64) -> Entry? { entry("user", ago: ago, data: ["text": text, "clientNonce": "n\(seq + 1)", "status": "sent"]) }
        func kai(_ text: String, ago: Int64) -> Entry? { entry("user", ago: ago, data: ["text": text, "status": "sent"]) }
        func agent(_ by: String, _ text: String, ago: Int64) -> Entry? { entry("agent", ago: ago, data: ["text": text, "final": true, "author": by]) }
        func pointer(_ by: String, on: String, ago: Int64, reason: String = "ask", ask: [String: Any]? = nil) -> Entry? {
            var data: [String: Any] = ["text": "\(by) is waiting for the owner to answer a card.", "style": "info", "notice": "roomCardWaiting",
                                       "agent": by, "state": "waiting", "waitingOn": on, "ownerName": "Kai", "reason": reason]
            if let ask { data["card"] = "q-\(by)"; data["ask"] = ask }
            return entry("notice", ago: ago, data: data)
        }
        // `invitee-group-asked`: her ask for Ben is waiting on Kai, the one for Mia was answered (the host's own line follows it).
        func invitePointer(_ invitee: String, _ state: String, _ proposer: String, _ ago: Int64) -> Entry? {
            return entry("notice", ago: ago, data: [
                "text": "\(proposer) wants to invite \(invitee) \u{00B7} waiting on Kai", "style": "info", "notice": "roomCardWaiting",
                "agent": invitee, "state": state, "waitingOn": "owner", "ownerName": "Kai", "kind": "roomInvite", "proposer": proposer,
                "invitee": invitee,
            ])
        }
        func asked() -> [Entry?] {
            store.roomInvitesAsked[id] = ["ben"]
            return [invitePointer("Mia", "closed", "Jasmine", 5), entry("agent", ago: 4, data: ["text": "Kai let Mia in.", "author": "", "final": true, "unanswered": true]), invitePointer("Ben", "waiting", "Jasmine", 1)]
        }
        // `invitee-group-unsent`: her message and Kai's, both taken back (no words are left), then one still inside its window.
        func unsent() -> [Entry?] {
            [entry("user", ago: 3, data: ["text": "", "clientNonce": "n\(seq + 1)", "status": "unsent"]),
             entry("user", ago: 2, data: ["text": "", "status": "unsent"]),
             hers("Sorry, wrong group. Ignore the last two.", ago: 0)]
        }
        // `invitee-group`: a third person's message with a picture.
        func guest() -> Entry? {
            entry("user", ago: 0, data: ["text": "@video here is the booth.\nCan the cut open on it?", "status": "sent",
                                         "sender": ["person": "guest-1a2b3c", "name": "Robin Park"],
                                         "attachments": [store.demoPicture()]])
        }
        let subtitles: [String: Any] = [
            "title": "Subtitles in Chinese only, or Chinese and English?",
            "options": [["optionId": "zh", "name": "中文", "kind": "allow_once"], ["optionId": "both", "name": "中文 + English", "kind": "allow_once"]],
        ]
        let list: [Entry?] = [
            hers("@video can you cut the expo film to 30 s for LinkedIn, ending on the new PDF report?", ago: 9),
            agent("video", "Here's a 30 s cut. It ends on the dashboard, then the report download.", ago: 7),
            pointer("video", on: "jasmine", ago: 6, ask: subtitles),
            kai("Report fix is merged. Ready for production?", ago: 4),
            pointer("coder", on: "owner", ago: 3),
            hers("@coder can the PDF carry our logo on the cover?", ago: 1),
            pointer("coder", on: "owner", ago: 1, reason: "hold"),
        ] + (DemoScreens.name == "invitee-group" ? [guest()] : []) + (DemoScreens.name == "invitee-group-asked" ? asked() : []) + (DemoScreens.name == "invitee-group-unsent" ? unsent() : [])
        store.entries[id] = list.compactMap { $0 }
        store.historyComplete.insert(id)
        store.setComposerDraft("", for: id)
        if DemoScreens.isGroupPeople { seedGroupPeopleMember(store, now: now) }
    }
}

extension BotStore {
    /// `-kithDemoArrive` over `invitee-group`: the reader goes up to the first message, Kai and Robin write, the reader
    /// sends, and Kai answers. A simulator check cannot swipe or have somebody else write.
    func demoArrivals(chat: String) async {
        try? await Task.sleep(for: .seconds(4))
        if let first = entries[chat]?.first { jump(chat: chat, entry: first.id) }
        let others: [[String: Any]] = [
            ["text": "Shipping the report at five."],
            ["text": "I can bring the booth photos.", "sender": ["person": "guest-1a2b3c", "name": "Robin Park"]],
        ]
        var seq = 100
        func arrive(_ data: [String: Any]) {
            let now = Int64(Date.now.timeIntervalSince1970 * 1000)
            let json: [String: Any] = ["id": "arrive\(seq)", "seq": seq, "botId": chat, "rev": seq, "kind": "user", "turn": seq,
                                       "data": data, "createdAt": now, "updatedAt": now]
            seq += 1
            if let entry = (try? JSONSerialization.data(withJSONObject: json)).flatMap({ try? JSONDecoder().decode(Entry.self, from: $0) }) { upsert(entry) }
        }
        for data in others {
            try? await Task.sleep(for: .seconds(5))
            arrive(data)
        }
        // A burst that puts the end more than a screen below, where the jump button shows. A row not yet drawn counts
        // at the list's estimate, so it takes several.
        for text in ["The stand is by door B.", "Badges are at the desk.", "Parking is round the back.", "Doors open at nine.",
                     "The film loops all day.", "Bring the spare cable."] {
            arrive(["text": text])
        }
        try? await Task.sleep(for: .seconds(8))
        send("Thanks, both. See you at five.", to: chat)
        // The reader is back at the end now: the next one has to be followed.
        try? await Task.sleep(for: .seconds(6))
        arrive(["text": "Five it is."])
    }
}
#endif
