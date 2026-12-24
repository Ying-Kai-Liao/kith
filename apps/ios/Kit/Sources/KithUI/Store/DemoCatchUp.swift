#if DEBUG
import KithKit
import Foundation

/// The `catch-up-offer`, `catch-up-writing`, `catch-up-written` and `catch-up-failed` demos (`-xxl` after the last for a large
/// type size): Jasmine's "5 Dec demo" after 23 new messages, with the designer's four states of the "Catch me up" line
/// (group-catch-up). The offer runs through the real path: a stored read point and the entries.
extension DemoScreens {
    public static var isCatchUp: Bool { name?.hasPrefix("catch-up") == true }
    static var catchUpXXL: Bool { name?.hasSuffix("-xxl") == true }

    /// The state the demo opens in; the offer is the idle one and comes from the entries.
    static var catchUpPhase: (phase: CatchUpSession.Phase, request: CatchUpLogic.Offer?)? {
        let offer = CatchUpLogic.Offer(count: 23, plus: false, after: 4)
        switch name {
        case "catch-up-writing": return (.writing(count: 23, plus: false), offer)
        case "catch-up-written", "catch-up-written-xxl":
            return (.done(text: "Ben is waiting for your yes on moving the launch to Thursday. Mia approved the landing copy, and Coder opened the pull request for the invite page. Still open: who records the demo.", used: 23, total: 23), offer)
        case "catch-up-failed": return (.failed("Couldn\u{2019}t catch up."), offer)
        default: return nil
        }
    }
}

extension AccountStore {
    @MainActor
    static func seedCatchUp(_ store: BotStore, now: Int64) {
        let id = DemoScreens.inviteeGroupId, minute: Int64 = 60_000
        func entry(_ seq: Int64, _ kind: String, _ text: String, author: String? = nil) -> Entry? {
            var data: [String: Any] = ["text": text]
            if kind == "user" { data["status"] = "sent" } else { data["final"] = true; data["author"] = author ?? "" }
            let json: [String: Any] = ["id": "c\(seq)", "seq": seq, "botId": id, "rev": seq, "kind": kind, "turn": seq, "data": data,
                                       "createdAt": now - (40 - seq) * minute, "updatedAt": now - (40 - seq) * minute]
            return (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(Entry.self, from: $0) }
        }
        let lines: [(String, String?)] = [
            ("Morning. Where are we on the invite page?", nil), ("Copy is in; waiting on the final image.", "coder"),
            ("Can we move the launch to Thursday?", nil), ("I need Ben's yes for that.", nil),
            ("Pulling the numbers for the launch email.", "coder"), ("Mia, can you look at the landing copy?", nil),
            ("Looking now.", nil), ("Two small edits, otherwise fine.", nil),
            ("Applied both edits.", "coder"), ("Approved from my side.", nil),
            ("The invite page build is green.", "coder"), ("Nice. Who tests it on a phone?", nil),
            ("I can do it after lunch.", nil), ("Opening the pull request now.", "coder"),
            ("Pull request is up for the invite page.", "coder"), ("Thanks. Ben, any news on Thursday?", nil),
            ("Checking with the team.", nil), ("They are fine with Thursday if the demo is ready.", nil),
            ("Then who records the demo?", nil), ("Not me, I am travelling.", nil),
            ("I can take notes but not record.", nil), ("Let's park it until tomorrow.", nil),
            ("Ben is waiting for your yes on Thursday.", "coder"),
        ]
        var list: [Entry?] = (1...4).map { entry(Int64($0), "user", "Earlier message \($0)") }
        for (i, line) in lines.enumerated() { list.append(entry(Int64(5 + i), line.1 == nil ? "user" : "agent", line.0, author: line.1)) }
        store.entries[id] = list.compactMap { $0 }
        store.historyComplete.insert(id)
        // Her read point on this device: the last message she saw on her previous visit.
        UserDefaults.standard.set(Int64(4), forKey: CatchUpLogic.key(room: id, stay: 1))
    }
}
#endif
