import KithKit
import Foundation

/// An invited person's rooms (SPEC §8-§10). Each room in `myRooms` is a group in the roster; the host sends nothing to
/// people on its events stream, so a room is read on open and on foreground, and its list on connect.
extension BotStore {
    func refreshMyRooms() async {
        // `myRooms` is restored from the file, and the list below is compared with it.
        await cacheReady()
        guard !isOwner, let client, !retired else { return }
        let rooms: [HostContract.MyRoom]
        do {
            rooms = try await client.myRooms()
        } catch {
            return // a host before rooms with people (or with the setting off) has none
        }
        // What a launch restored too: a room the list does not name is closed, and so is a cached group bot with no room behind it.
        let cachedRooms = MemberRoomLogic.cachedRoomIds(restored: Array(myRooms.keys), bots: Array(bots.values))
        for id in MemberRoomLogic.closed(before: cachedRooms, after: rooms) { closeRoom(id) }
        for room in rooms {
            closedRooms[room.id] = nil
            // A removed-and-added-again person has a new stay: what the old one showed is dropped before the room is read again.
            if MemberRoomLogic.stayChanged(known: myRooms[room.id], fresh: room) {
                entries[room.id] = nil
                historyComplete.remove(room.id)
            }
            let last = chat(room.id).last { $0.seq != Int64.max }
            if let bot = MemberRoomLogic.bot(for: room, lastAt: last?.createdAt, lastMessage: RoomUnsend.preview(last: last) ?? last?.data.text) { bots[room.id] = bot }
        }
        myRooms = Dictionary(uniqueKeysWithValues: rooms.map { ($0.id, $0) })
        liveRooms = true
        photos.keep(only: RoomFaces.hashes(rooms: rooms))
        scheduleSave()
    }

    /// The owner took this chat's agent away from an invited person: `hello` no longer grants it. Computed, so giving
    /// the agent back brings the chat back by itself (what `applyAccess` dropped is fetched again). Never a room (its list may be stale; see `closeRoom`), and never before a hello or for the owner.
    func lostAccess(_ botId: String) -> Bool {
        guard let granted = hello?.grantedAgents, let bot = bots[botId], !bot.isGroup,
              let agent = bot.hqAgent, !agent.isEmpty else { return false }
        return !granted.contains { $0.agent == agent }
    }

    /// Run on every hello. A lost chat's messages leave the phone, but only what the computer can send again: the grant
    /// list also misses an agent whose access check went unanswered. Unsent messages ("local-"), their files and drafts
    /// stay, hidden, and so does the bot, which names the cover. The host sends only changes since `rev`, so a lost
    /// chat's id is kept with the mirror (`wipedChats`), and once it is granted again everything is fetched from rev 0.
    func applyAccess() {
        let lost = Set(bots.keys.filter(lostAccess))
        let back = wipedChats.subtracting(lost)
        var changed = false
        for id in lost {
            if let list = entries[id] {
                let unsent = list.filter { $0.id.hasPrefix("local-") }
                if unsent.count != list.count {
                    entries[id] = unsent
                    changed = true
                }
            }
            historyComplete.remove(id)
            replyQuotes[id] = nil
            feed.dropAsks(chat: id)
            if var bot = bots[id], bot.lastMessage != nil || bot.lastSummary != nil || !bot.activity.isEmpty {
                bot.lastMessage = nil
                bot.lastSummary = nil
                bot.activity = ""
                bots[id] = bot
                changed = true
            }
            if wipedChats.insert(id).inserted { changed = true }
        }
        if !back.isEmpty {
            wipedChats.subtract(back)
            refetchAll()
            changed = true
        }
        guard changed else { return }
        onRosterChanged?()
        saveSoon()
    }

    /// The line over an open chat that has ended for this person; nil while it goes on.
    func closedLine(_ botId: String) -> String? {
        if let room = closedRooms[botId] { return MemberRoomLogic.closedLine(room: room) }
        if lostAccess(botId), let name = bots[botId]?.name { return "\(name) is no longer shared with you." }
        return nil
    }

    /// The room is gone for this person (left, removed, closed): the cache is dropped and the view says so.
    func closeRoom(_ id: String) {
        if let name = bots[id]?.name ?? myRooms[id]?.name { closedRooms[id] = name }
        myRooms[id] = nil
        bots[id] = nil
        entries[id] = nil
        if selection == id { selection = nil }
        scheduleSave()
    }

    /// The messages the person may see; a refusal means the room closed under them.
    func loadRoom(_ id: String) async {
        guard let client, myRooms[id] != nil else { return }
        do {
            for e in try await client.history(botId: id, beforeSeq: Int64.max, limit: 100) { upsert(e) }
            roomReads[id, default: 0] += 1
        } catch {
            if MemberRoomLogic.isClosedRefusal(error) { closeRoom(id) } else { await refreshMyRooms() }
        }
    }

    func leaveRoom(_ id: String) async {
        do {
            try await client?.leaveRoom(id)
            closeRoom(id)
        } catch {
            lastError = error.localizedDescription
            await refreshMyRooms()
        }
    }
}
