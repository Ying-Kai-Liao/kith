import Foundation

/// A person in a group as their face and card need them.
public struct RoomFace: Equatable, Sendable, Identifiable {
    /// The id the chat and the lists know them by: the owner is `owner`.
    public var id: String
    /// What seeds the drawn sky: their key, `owner` for the owner.
    public var seed: String
    public var name: String
    /// The hash of their photo; nil draws the sky.
    public var hash: String?
    /// What `roomPhoto` is asked with: nil for the owner.
    public var key: String?
    /// The card's line under the name; nil for someone no longer in the group.
    public var role: String?
    /// The sky the computer names for them; nil draws from `seed`.
    public var sky: Int?

    public init(id: String, seed: String, name: String, hash: String? = nil, key: String? = nil, role: String? = nil, sky: Int? = nil) {
        self.id = id
        self.seed = seed
        self.name = name
        self.hash = hash
        self.key = key
        self.role = role
        self.sky = sky
    }
}

/// Matching people to the photos the computer names: from `myRooms` for an invited person, from `people` for the owner.
public enum RoomFaces {
    public static let ownerRole = "Owner"
    public static let invitedByYou = "Invited by you"

    /// An invited person's side. `id` is a sender's key, or `owner`. Someone who has left keeps the name sent with the
    /// line and a drawn face. `sent` is the sky that came with their message, which is all there is once they've left.
    public static func member(_ room: HostContract.MyRoom, id: String, name: String, sent: Int? = nil) -> RoomFace {
        let members = room.members ?? []
        if id == PersonSky.ownerSeed {
            let owner = members.first(where: \.owner)
            return RoomFace(id: id, seed: PersonSky.ownerSeed, name: name, hash: owner?.photo, role: ownerRole, sky: owner?.sky.map { Int($0) } ?? sent)
        }
        guard let member = members.first(where: { !$0.owner && $0.key == id }) else {
            return RoomFace(id: id, seed: id, name: name, sky: sent)
        }
        let inviter = PersonName.usable(room.ownerName).map(PersonName.first) ?? "the owner"
        return RoomFace(id: id, seed: id, name: name, hash: member.photo, key: member.key, role: "Invited by \(inviter)", sky: member.sky.map { Int($0) } ?? sent)
    }

    /// Everyone else in an invited person's room, the owner first.
    public static func memberGroup(_ room: HostContract.MyRoom) -> [RoomFace] {
        let others = (room.members ?? []).filter { !$0.you }
        return (others.filter(\.owner) + others.filter { !$0.owner }).map { m in
            let id = m.owner ? PersonSky.ownerSeed : m.key ?? m.name
            let name = m.owner ? MemberRoomLogic.ownerName(room) : PersonName.shown(m.name, id: m.key)
            var face = member(room, id: id, name: name)
            // A computer that lists no key still names the sky.
            face.sky = face.sky ?? m.sky.map { Int($0) }
            return face
        }
    }

    /// The owner's side. `id` is a person id (or their key). A photo only for someone in this room now who isn't paused.
    public static func owner(id: String, name: String, people: [HostPerson], stays: [RoomStay], ownerPhoto: String?,
                             ownerSky: Int? = nil, sent: Int? = nil) -> RoomFace {
        if id == PersonSky.ownerSeed {
            return RoomFace(id: id, seed: PersonSky.ownerSeed, name: name, hash: ownerPhoto, role: ownerRole, sky: ownerSky ?? sent)
        }
        let row = people.first { $0.personId == id || $0.key == id }
        let seed = row?.seed ?? id
        guard RoomPeopleLogic.openStay(stays, person: row?.personId ?? id) != nil else { return RoomFace(id: id, seed: seed, name: name, sky: row?.sky ?? sent) }
        return RoomFace(id: id, seed: seed, name: name, hash: row?.revoked == true ? nil : row?.photo, key: row?.key, role: invitedByYou, sky: row?.sky ?? sent)
    }

    /// Every photo an invited person's rooms still name: what the cache keeps.
    public static func hashes(rooms: [HostContract.MyRoom]) -> Set<String> {
        Set(rooms.flatMap { ($0.members ?? []).compactMap(\.photo) })
    }

    /// The same for the owner.
    public static func hashes(people: [HostPerson], ownerPhoto: String?) -> Set<String> {
        Set(people.filter { !$0.revoked }.compactMap(\.photo) + [ownerPhoto].compactMap { $0 })
    }
}
