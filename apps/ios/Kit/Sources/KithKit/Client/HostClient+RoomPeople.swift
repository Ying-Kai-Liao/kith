import Foundation

/// People in group rooms (serve/host/src/api/room_people.rs). The owner adds and removes; an invited person lists
/// their rooms and leaves. A host before rooms with people answers "unknown method" (`InviteProof.isUnknownMethod`).
public protocol RoomPeopleHost: Sendable {
    func roomPeople(room: String) async throws -> HostContract.RoomPeople
    func addRoomPerson(room: String, person: String) async throws
    func removeRoomPerson(room: String, person: String) async throws
}

public extension HostClient {
    func roomPeople(room: String) async throws -> HostContract.RoomPeople {
        try await call(.roomPeople, HostContract.RoomPeopleParams(room: room))
    }

    /// The host's refusal text is user-ready (an outside bot in the room, a missing grant); it is thrown as is.
    func addRoomPerson(room: String, person: String) async throws {
        let _: HostContract.RoomPersonChange = try await call(.addRoomPerson, HostContract.AddRoomPersonParams(room: room, person: person), timeout: 60)
    }

    func removeRoomPerson(room: String, person: String) async throws {
        let _: HostContract.RoomPersonChange = try await call(.removeRoomPerson, HostContract.RemoveRoomPersonParams(room: room, person: person), timeout: 60)
    }

    /// An invited person's rooms right now, each with the stay its posts must carry.
    func myRooms() async throws -> [HostContract.MyRoom] {
        let res: HostContract.MyRooms = try await call(.myRooms)
        return res.rooms
    }

    /// The bytes of one face in a room: the person with `key`, or the owner without one. Refused for anyone not in the room.
    func roomPhoto(room: String, key: String?) async throws -> HostContract.RoomPhoto {
        try await call(.roomPhoto, HostContract.RoomPhotoParams(room: room, key: key))
    }

    /// An invited person brings one of the agents they were given into a room they are in. A repeat changes nothing.
    func addRoomAgent(room: String, agent: String) async throws {
        let _: HostContract.RoomAgentChange = try await call(.addRoomAgent, HostContract.AddRoomAgentParams(room: room, agent: agent), timeout: 60)
    }

    /// Takes back an agent they added; the host refuses any other.
    func removeRoomAgent(room: String, agent: String) async throws {
        let _: HostContract.RoomAgentChange = try await call(.removeRoomAgent, HostContract.RemoveRoomAgentParams(room: room, agent: agent), timeout: 60)
    }

    /// An invited person asks the owner to let someone into a room. A repeat of the same name joins the open card (`repeat`).
    func proposeRoomInvite(room: String, name: String, contact: String?) async throws -> HostContract.RoomInviteProposed {
        try await call(.proposeRoomInvite, HostContract.ProposeRoomInviteParams(room: room, name: name, contact: contact), timeout: 60)
    }

    /// The owner's answer to a room-invite card. For "Let them in" the reply carries the invite link, which is a password: the
    /// caller shares it once and keeps nothing. Not replayed (a second answer finds the card closed, with no link).
    func answerRoomInvite(entryId: String, optionId: String) async throws -> RoomInviteAnswer {
        struct Body: Encodable { var entryId: String; var optionId: String }
        return try await call(.respondPermission, Body(entryId: entryId, optionId: optionId), timeout: 60)
    }

    func leaveRoom(_ room: String) async throws {
        let _: HostContract.RoomLeft = try await call(.leaveRoom, HostContract.LeaveRoomParams(room: room))
    }

    /// Turns this person's own notifications for a group off (`muted`) or on again.
    func muteRoom(_ room: String, muted: Bool) async throws {
        let _: Empty = try await call(.muteRoom, HostContract.MuteRoomParams(room: room, on: muted))
    }

    /// `createInvite` that also adds the person to these group rooms once they accept, and binds the invite to an email or phone.
    func createInvite(name: String?, personId: String?, agents: [String: InviteRole], rooms: [String], address: String? = nil, note: String? = nil) async throws -> CreatedInvite {
        struct Body: Encodable { var name: String?; var personId: String?; var agents: [String: InviteRole]; var rooms: [String]?; var address: String?; var note: String? }
        return try await call("createInvite", Body(name: name, personId: personId, agents: agents, rooms: rooms.isEmpty ? nil : rooms, address: address, note: note), timeout: 60)
    }
}

extension HostClient: RoomPeopleHost {}
