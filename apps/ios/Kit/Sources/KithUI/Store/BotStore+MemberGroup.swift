import KithKit
import Foundation

/// An invited person's group with the owner's agents: whose agents are in the room, bringing one of hers in or taking it
/// back, and answering an agent's question to her (host `addRoomAgent`, `removeRoomAgent`, `respondPermission`).
extension BotStore {
    /// The room's agents, each marked with her grant when she has one.
    public func groupAgents(_ room: String) -> [GroupAgent] {
        MemberGroupLogic.agents(room: myRooms[room], granted: hello?.grantedAgents)
    }

    /// Whether a bot's "working" is a run. In her group `needsInput` is a card waiting on Kai or on her (a hold, an ask): nothing
    /// is running, so neither the working pill nor Stop shows for it.
    func showsWorking(_ bot: Bot) -> Bool { !(myRooms[bot.id] != nil && bot.status == "needsInput") }

    public func groupOwner(_ room: String) -> String { MemberRoomLogic.ownerName(myRooms[room]) }

    /// One call per agent at a time: a second tap while the first is on its way does nothing.
    public func addRoomAgent(_ agent: String, to room: String) async {
        await changeRoomAgent(agent, in: room, adding: true)
    }

    /// Takes back an agent she added; the host refuses any other, and its words show.
    public func removeRoomAgent(_ agent: String, from room: String) async {
        await changeRoomAgent(agent, in: room, adding: false)
    }

    private func changeRoomAgent(_ agent: String, in room: String, adding: Bool) async {
        guard roomAgentsWorking[room]?.contains(agent) != true else { return }
        roomAgentsWorking[room, default: []].insert(agent)
        defer { roomAgentsWorking[room]?.remove(agent) }
        do {
            let client = try await ready()
            if adding { try await client.addRoomAgent(room: room, agent: agent) } else { try await client.removeRoomAgent(room: room, agent: agent) }
            if adding { roomAgentsAdded[room, default: []].insert(agent) } else { roomAgentsAdded[room]?.remove(agent) }
            // The list names the room's agents again; nothing is pushed to a person.
            await refreshMyRooms()
        } catch {
            lastError = error.localizedDescription
        }
    }

    /// Answers her question (`entry` is `MemberGroupLogic.ask(from:)`). A refusal because the card closed meanwhile (Kai or the
    /// clock answered first) is not an error: the question shows as answered.
    public func answerRoomAsk(_ entry: Entry, option: String) {
        guard answering[entry.id] == nil, !roomAsksClosed.contains(entry.id) else { return }
        Motion.animate { answering[entry.id] = option }
        Task {
            do {
                try await withLink(replay: true) { try await $0.respondPermission(entryId: entry.id, optionId: option) }
                roomAsksClosed.insert(entry.id)
            } catch {
                if MemberGroupLogic.isAnsweredRefusal(error) { roomAsksClosed.insert(entry.id) } else { lastError = error.localizedDescription }
            }
            Motion.animate { answering[entry.id] = nil }
        }
    }
}
