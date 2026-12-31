#if DEBUG
import KithKit
import Foundation

/// More states of the group-people demos (designer group-people, parts 3, 10, 13 and 14), each over the same group:
/// `-at` and `-at-in` (the @ list after "@" and "@in"), `-links`, `-edges` (your own @name, a card and, for the owner,
/// the working line) and, for an invited person, `-joins`.
extension AccountStore {
    @MainActor
    static func seedGroupChatStates(_ store: BotStore, room id: String, now: Int64) {
        guard let screen = DemoScreens.name else { return }
        let member = store.myRooms[id] != nil
        let minute: Int64 = 60_000
        var seq: Int64 = 100
        func entry(_ kind: String, ago: Int64, data: [String: Any]) -> Entry? {
            seq += 1
            let json: [String: Any] = ["id": "c\(seq)", "seq": seq, "botId": id, "rev": seq, "kind": kind, "turn": seq, "data": data,
                                       "createdAt": now - ago * minute, "updatedAt": now - ago * minute]
            return (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(Entry.self, from: $0) }
        }
        let ines = member ? "p_0000000000000001" : "ines", callum = member ? "p_0123456789abcdef" : "callum"
        let agent = member ? "coder" : "ada"
        func from(_ person: String, _ name: String, _ text: String, ago: Int64) -> Entry? {
            entry("user", ago: ago, data: ["text": text, "status": "sent", "sender": ["person": person, "name": name]])
        }
        func theirs(_ text: String, ago: Int64) -> Entry? {
            member ? from(callum, "Callum Alexander Reid-Fitzgerald", text, ago: ago) : from(ines, "Ines Duarte", text, ago: ago)
        }
        func mine(_ text: String, ago: Int64) -> Entry? { entry("user", ago: ago, data: ["text": text, "clientNonce": "c\(seq)", "status": "sent"]) }
        func said(_ text: String, ago: Int64) -> Entry? { entry("agent", ago: ago, data: ["text": text, "final": true, "author": agent]) }

        if screen.hasSuffix("-at") || screen.hasSuffix("-at-in") {
            store.setComposerDraft(screen.hasSuffix("-in") ? "@in" : "@", for: id)
        } else if screen.hasSuffix("-links") {
            store.entries[id] = [
                theirs("This is the paper: https://northgateprint.example/a5", ago: 9),
                theirs("And the long one: https://northgateprint.example/orders/spring-menu/a5-folded-once?proof=2", ago: 9),
                mine("Ordered. www.northgateprint.example", ago: 7),
                said("The size is in [their print guide](https://northgateprint.example/guide).", ago: 6),
                said("Also at https://northgateprint.example/sizes. Not `https://inside.code.example` and not [this](javascript:alert(1)).", ago: 5),
            ].compactMap { $0 }
        } else if screen.hasSuffix("-edges") {
            let you = member ? "@Ines Duarte" : "@Ada"
            var list: [Entry?] = [
                theirs("\(you) can you send it?", ago: 9),
                theirs("The printer asked for the file again, \(you) do you have it?", ago: 9),
                said("Breakfast leads now.", ago: 8),
            ]
            if member {
                list.append(entry("notice", ago: 8, data: [
                    "text": "Coder is waiting for someone to answer a card.", "style": "info", "notice": "roomCardWaiting", "agent": "Coder",
                    "state": "waiting", "waitingOn": "p_0000000000000001", "reason": "ask", "card": "q-paper",
                    "ask": ["title": "Which paper for the menu?", "options": [["optionId": "matt", "name": "Matt", "kind": "allow_once"],
                                                                          ["optionId": "un", "name": "Uncoated", "kind": "allow_once"]]]]))
            } else {
                list.append(entry("permission", ago: 8, data: [
                    "status": "pending", "toolName": "AskUserQuestion", "toolKind": "other", "title": "Which paper for the menu?", "author": agent,
                    "options": [["optionId": "matt", "name": "Matt", "kind": "allow_once"], ["optionId": "un", "name": "Uncoated", "kind": "allow_once"]]]))
            }
            list.append(theirs(member ? "Your pick, Ines." : "Matt, please.", ago: 1))
            store.entries[id] = list.compactMap { $0 }
            // Only the owner's computer says who is working.
            if !member {
                store.bots[id]?.status = "working"
                store.bots[id]?.activity = "Reading menu.md"
                store.bots[id]?.startedAt = now - 12_000
                store.bots[id]?.workingLanes = [WorkingLane(chat: id, thread: nil)]
                store.bots[agent]?.status = "working"
                store.bots[agent]?.workingLanes = [WorkingLane(chat: id, thread: nil)]
            }
        } else if screen.hasSuffix("-joins") {
            func line(_ notice: String, _ key: String, _ name: String, ago: Int64) -> Entry? {
                entry("notice", ago: ago, data: ["text": "\(name) \(notice == "personLeft" ? "left" : "joined")", "notice": notice,
                                                 "person": ["id": key, "name": name, "sky": 2]])
            }
            store.entries[id] = [
                line("personJoined", "user_ines", "林美", ago: 30),
                theirs("The file is nearly ready.", ago: 20),
                line("personJoined", callum, "Callum Alexander Reid-Fitzgerald", ago: 10),
                mine("Welcome.", ago: 9),
                line("personLeft", "p_gone", "Sam Hall", ago: 1),
            ].compactMap { $0 }
        }
    }
}
#endif
