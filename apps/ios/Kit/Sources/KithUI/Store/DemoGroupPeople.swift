#if DEBUG
import KithKit
import UIKit

/// The `*-group-people*` and `room-people*` demos: a group whose people have photos, one without, and a Chinese name
/// (designer group-people). Everyone is invented and every picture is drawn here.
/// `invitee-group-people` (`-info`, `-card`, `-list`, `-notice`, `-notice-after`) is an invited person's app; `room-people`
/// (`-info`, `-list`, `-reply`, `-notice`, `-notice-after`) the owner's. The `-notice` ones have live lists, so the line
/// about your photo shows; `-after` has a message arrive once it has counted.
extension DemoScreens {
    static var isGroupPeople: Bool { name?.hasPrefix("invitee-group-people") == true || name?.hasPrefix("room-people") == true }
}

private let ownerHash = String(repeating: "a", count: 64)
private let inesHash = String(repeating: "b", count: 64)

/// A head and shoulders in two flat colours.
@MainActor private func drawnPhoto(_ back: UIColor, _ fore: UIColor) -> UIImage {
    UIGraphicsImageRenderer(size: CGSize(width: 396, height: 396)).image { context in
        back.setFill()
        context.fill(CGRect(x: 0, y: 0, width: 396, height: 396))
        fore.setFill()
        context.cgContext.fillEllipse(in: CGRect(x: 128, y: 80, width: 140, height: 160))
        context.cgContext.fillEllipse(in: CGRect(x: 68, y: 262, width: 260, height: 220))
    }
}

extension AccountStore {
    @MainActor
    private static func seedDrawnPhotos(_ store: BotStore) {
        store.photos.demo = [ownerHash: drawnPhoto(.systemOrange, .systemBrown), inesHash: drawnPhoto(.systemTeal, .systemIndigo)]
    }

    /// The invited person's group: she is Ines.
    @MainActor
    static func seedGroupPeopleMember(_ store: BotStore, now: Int64) {
        func decode<T: Decodable>(_ json: [String: Any]) -> T? {
            (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
        }
        let id = DemoScreens.inviteeGroupId, minute: Int64 = 60_000
        store.myRooms[id] = HostContract.MyRoom(
            id: id, name: "Spring menu", agents: ["coder"], agentList: [HostContract.MyRoomAgent(id: "coder", name: "Coder")],
            ownerName: "Rowan Pike", stay: 1,
            members: [HostContract.MyRoomMember(name: "Rowan Pike", owner: true, you: false, photo: ownerHash),
                      HostContract.MyRoomMember(name: "Ines Duarte", owner: false, you: true, key: "p_0000000000000001", photo: inesHash),
                      HostContract.MyRoomMember(name: "Callum Alexander Reid-Fitzgerald", owner: false, you: false, key: "p_0123456789abcdef"),
                      HostContract.MyRoomMember(name: "林美", owner: false, you: false, key: "user_ines")],
            muted: DemoScreens.name == "invitee-group-people-info-muted")
        if var bot = store.bots[id] {
            bot.name = "Spring menu"
            store.bots[id] = bot
        }
        var seq: Int64 = 0
        func entry(_ kind: String, ago: Int64, data: [String: Any]) -> Entry? {
            seq += 1
            return decode(["id": "p\(seq)", "seq": seq, "botId": id, "rev": seq, "kind": kind, "turn": seq, "data": data,
                           "createdAt": now - ago * minute, "updatedAt": now - ago * minute])
        }
        func from(_ key: String, _ name: String, _ text: String, ago: Int64) -> Entry? {
            entry("user", ago: ago, data: ["text": text, "status": "sent", "sender": ["person": key, "name": name]])
        }
        store.entries[id] = [
            entry("user", ago: 30, data: ["text": "Menu goes to print on Friday.", "status": "sent"]),
            entry("user", ago: 29, data: ["text": "Can everyone check one section?", "status": "sent"]),
            from("p_0123456789abcdef", "Callum Alexander Reid-Fitzgerald", "Drinks are done. The cider price changed.", ago: 12),
            from("user_ines", "林美", "甜点的照片明天给你。", ago: 11),
            entry("user", ago: 10, data: ["text": "I'll take the starters.", "clientNonce": "mine", "status": "sent"]),
            entry("agent", ago: 9, data: ["text": "The print file is ready to fill in.", "final": true, "author": "coder"]),
            from("p_0123456789abcdef", "Callum Alexander Reid-Fitzgerald", "@Ines Duarte thanks. @Coder can you send it?", ago: 2),
        ].compactMap { $0 }
        store.historyComplete.insert(id)
        seedDrawnPhotos(store)
        showPhotoNotice(store, room: id) { from("p_0123456789abcdef", "Callum Alexander Reid-Fitzgerald", "Printed. The copies come on Saturday.", ago: -1) }
        seedGroupChatStates(store, room: id, now: now)
        if DemoScreens.name == "invitee-group-people-alerts" { seedGroupAlerts(store, now: now) }
    }

    /// `invitee-group-people-alerts`: the list with every mark a row has (designer group-people 5 and 11).
    @MainActor
    private static func seedGroupAlerts(_ store: BotStore, now: Int64) {
        func room(_ id: String, _ name: String, agents: [String], people: [String], said: String?, ago: Int64,
                  unread: Int = 0, unreadPeople: Int = 0, muted: Bool = false) {
            let members = people.enumerated().map { i, person in
                HostContract.MyRoomMember(name: person, owner: i == 0, you: i == 1, key: i == 0 ? nil : "p_\(id)\(i)")
            }
            let mine = HostContract.MyRoom(id: id, name: name, agents: agents, ownerName: people.first, stay: 1, members: members,
                                           unread: Int64(unread), unreadPeople: Int64(unreadPeople), muted: muted)
            store.myRooms[id] = mine
            store.bots[id] = MemberRoomLogic.bot(for: mine, lastAt: now - ago * 60_000, lastMessage: said)
        }
        let id = DemoScreens.inviteeGroupId
        store.myRooms[id]?.unread = 2
        store.myRooms[id]?.unreadPeople = 2
        if let mine = store.myRooms[id] {
            store.bots[id] = MemberRoomLogic.bot(for: mine, lastAt: now - 1 * 60_000, lastMessage: "Ines: @Rowan Pike can you send it?")
        }
        room("stall", "Market stall", agents: ["designer"], people: ["Rowan Pike", "Ines Duarte", "林書瑜"],
             said: "林書瑜: 桌子要帶幾張？", ago: 9, unread: 5, unreadPeople: 5, muted: true)
        room("van", "Van share", agents: [], people: ["Rowan Pike", "Ines Duarte", "歐陽明"], said: "You: I'll bring the keys.", ago: 60 * 48, muted: true)
        room("print", "Print run", agents: ["designer"], people: ["Rowan Pike", "Ines Duarte"], said: "designer: The A5 file is in Files.", ago: 4, unread: 1)
        room("quiet", "Saturday", agents: ["designer"], people: ["Rowan Pike", "Ines Duarte", "Callum Bright"], said: nil, ago: 30)
    }

    @MainActor
    private static func showPhotoNotice(_ store: BotStore, room: String, later: @escaping () -> Entry?) {
        guard DemoScreens.name?.contains("-notice") == true else { return }
        (store.liveRooms, store.livePeople, store.liveStays) = (true, true, [room])
        guard DemoScreens.name?.hasSuffix("-after") == true else { return }
        Task {
            try? await Task.sleep(for: .seconds(4))
            if let entry = later() { store.entries[room]?.append(entry) }
        }
    }

    /// The owner's group: Ines (with a photo) and Callum (without) are in it.
    @MainActor
    static func seedGroupPeopleOwner(_ store: BotStore, now: Int64) {
        func decode<T: Decodable>(_ json: [String: Any]) -> T? {
            (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
        }
        let id = DemoScreens.roomId, minute: Int64 = 60_000
        if var bot = store.bots[id] {
            bot.name = "Spring menu"
            bot.members = ["ada"]
            store.bots[id] = bot
        }
        store.roomPeopleEnabled[id] = true
        store.roomStays[id] = [HostContract.RoomPerson(person: "ines", joinedGen: 1), HostContract.RoomPerson(person: "callum", joinedGen: 2)]
        store.ownerPhoto = ownerHash
        store.roomPeopleList = [
            HostPerson(personId: "ines", name: "Ines Duarte", agents: ["ada": .member], joined: true, key: "p_0000000000000001", photo: inesHash),
            HostPerson(personId: "callum", name: "Callum Reid", agents: ["ada": .member], joined: true, key: "p_0123456789abcdef"),
        ]
        var seq: Int64 = 0
        func entry(_ kind: String, ago: Int64, data: [String: Any]) -> Entry? {
            seq += 1
            return decode(["id": "p\(seq)", "seq": seq, "botId": id, "rev": seq, "kind": kind, "turn": seq, "data": data,
                           "createdAt": now - ago * minute, "updatedAt": now - ago * minute])
        }
        func from(_ person: String, _ name: String, _ text: String, ago: Int64) -> Entry? {
            entry("user", ago: ago, data: ["text": text, "status": "sent", "sender": ["person": person, "name": name]])
        }
        store.entries[id] = [
            entry("notice", ago: 30, data: ["text": "Ines Duarte joined", "style": "info", "notice": "personJoined",
                                            "person": ["id": "ines", "name": "Ines Duarte"]]),
            from("ines", "Ines Duarte", "Is the menu still going to print on Friday?", ago: 20),
            from("ines", "Ines Duarte", "I can take the starters.", ago: 19),
            entry("user", ago: 12, data: ["text": "@Ada Friday it is. Breakfast goes first.", "status": "sent"]),
            entry("agent", ago: 11, data: ["text": "Done. Breakfast leads now.", "final": true, "author": "ada"]),
            from("callum", "Callum Reid", "@Ines Duarte drinks are done. The cider price changed.", ago: 2),
        ].compactMap { $0 }
        if DemoScreens.name == "room-people-reply" {
            let long = """
            I checked every section against last week's supplier list.

            - Breakfast: the porridge price is current.
            - Lunch: the soup of the day needs a name before it goes to print.
            - Drinks: the cider changed, so both sizes are updated.

            The file is ready to send once the soup has a name.
            """
            store.entries[id]? += [
                entry("agent", ago: 1, data: ["text": long, "final": true, "author": "ada"]),
                entry("agent", ago: 1, data: ["text": "Print costs", "final": true, "author": "ada", "richCard": [
                    "type": "result", "v": 2, "snapshot": ["title": "Print costs", "rows": [
                        ["label": "A5, folded", "value": "120 copies"], ["label": "Total", "value": "$84"],
                    ]]]]),
            ].compactMap { $0 }
        }
        store.historyComplete.insert(id)
        seedDrawnPhotos(store)
        showPhotoNotice(store, room: id) { from("callum", "Callum Reid", "Printed. The copies come on Saturday.", ago: -1) }
        seedGroupChatStates(store, room: id, now: now)
    }
}
#endif
