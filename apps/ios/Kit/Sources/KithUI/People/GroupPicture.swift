import KithKit
import SwiftUI

/// One of the two faces in a group's picture.
public enum GroupTile: Equatable, Sendable {
    case person(RoomFace, PersonPicture?)
    case agent(CrewFace)
}

/// A group's own picture when people are in it: the first face large at the top left, the second smaller at the lower
/// right with a ring of the ground (designer group-people). People come first, never yourself.
struct GroupPicture: View {
    let tiles: [GroupTile]
    var size: CGFloat = 48

    var body: some View {
        ZStack(alignment: .topLeading) {
            if let first = tiles.first { tile(first, size: size * 0.72) }
            if tiles.count > 1 {
                tile(tiles[1], size: size * 0.54)
                    .padding(2)
                    .background(Palette.background, in: Circle())
                    .frame(width: size, height: size, alignment: .bottomTrailing)
                    // The ring sits outside the face, so the face keeps its own size at the corner.
                    .offset(x: 2, y: 2)
            }
        }
        .frame(width: size, height: size, alignment: .topLeading)
        .accessibilityHidden(true)
    }

    @ViewBuilder private func tile(_ tile: GroupTile, size: CGFloat) -> some View {
        switch tile {
        case let .person(face, picture):
            PersonFace(name: face.name, id: face.seed, size: size, picture: picture, sky: face.sky)
        case let .agent(face):
            BotAvatar(portrait: face.portrait, color: face.color, id: face.id, size: size * 0.8, state: .idle, showsBadge: false)
                .frame(width: size, height: size)
                .background(Palette.ink.opacity(0.06), in: Circle())
                .background(Palette.background, in: Circle())
        }
    }
}

extension BotStore {
    /// The picture of a group with other people in it; nil leaves the agents' own picture.
    func groupTiles(_ group: Bot) -> [GroupTile]? {
        let people = groupFaces(group.id)
        guard !people.isEmpty else { return nil }
        // An invited person has no bots for the owner's agents: the room lists them.
        let agents = myRooms[group.id] == nil ? members(of: group).map(CrewFace.init(bot:)) : groupAgents(group.id).map { agent in
            let look = agentLook(agent.id, in: group.id)
            return CrewFace(portrait: CrewAvatar.asset(source: look.source, id: agent.id, name: agent.name, isGroup: false), color: look.color, id: agent.id)
        }
        let tiles = people.map { GroupTile.person($0, picture($0, in: group.id)) } + agents.map { GroupTile.agent($0) }
        return Array(tiles.prefix(2))
    }
}
