import KithKit
import SwiftUI

/// Who the box of a group with people offers to @, and what their chip shows.
extension BotStore {
    /// Everyone but yourself and every agent in the group, ordered by `MentionList.ordered`. A removed or paused person
    /// is not offered.
    func mentionChoices(_ room: String) -> [MentionList.Choice] {
        let invitee = myRooms[room] != nil
        let people: [MentionList.Choice]
        let agents: [MentionList.Choice]
        if let mine = myRooms[room] {
            people = MentionList.people(of: mine)
            agents = groupAgents(room).map { .init(id: "agent:" + $0.id, name: $0.name, isPerson: false) }
        } else {
            people = MentionList.people(stays: roomStays[room] ?? [], list: roomPeopleList, name: knownPersonName)
            agents = (bots[room].map { members(of: $0) } ?? []).map {
                .init(id: "agent:" + $0.id, name: $0.name, isPerson: false, aliases: ["bot:" + $0.id])
            }
        }
        let written = allEntries(room).filter { $0.kind == "user" || $0.kind == "agent" }
            .sorted { $0.createdAt < $1.createdAt }
            .map { ThreadFeed.authorKey($0, invitee: invitee) }
        return MentionList.ordered(people: people, agents: agents, written: written)
    }
}

extension BotStore {
    /// Every name in the group that "@" can wake, outside bots included (they have no chip).
    func mentionAgentNames(_ room: String) -> [String] {
        if let mine = myRooms[room] { return MemberRoomLogic.agentNames(mine) }
        guard let group = bots[room] else { return [] }
        return members(of: group).map(\.name) + guestMembers(of: group).map(\.name)
    }
}

/// A chip's face at 18 pt: the person's photo or sky, the agent's picture.
struct MentionChoiceFace: View {
    let choice: MentionList.Choice
    let room: String
    @Environment(BotStore.self) private var model

    var body: some View {
        let id = String(choice.id.drop { $0 != ":" }.dropFirst())
        if choice.isPerson {
            let face = model.face(id, name: choice.name, in: room)
            PersonFace(name: face.name, id: face.seed, size: 18, picture: model.picture(face, in: room), sky: face.sky)
        } else if model.myRooms[room] == nil, let bot = model.bots[id] {
            CharacterAvatar(bot: bot, size: 18, animated: false)
        } else {
            let look = model.agentLook(id, in: room)
            PersonChatAgentFace(agent: id, name: choice.name, size: 18, source: look.source, color: look.color)
        }
    }
}
