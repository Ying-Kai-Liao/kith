import Foundation

/// Roles and routines of a group room (serve/host: setRoomRole, roomRoles, roomRoutines, roomRoutineSave, roomRoutine,
/// roomRoutineRuns). Owner only. The routine calls answer `GroupRoutines.unavailableText` until the host keeps group
/// routines; the roles work now.
public protocol GroupRoutinesHost: Sendable {
    func roomRoles(room: String) async throws -> HostContract.RoomRoles
    /// `agent` nil takes the role from whoever holds it. The answer is the room's whole role list.
    func setRoomRole(room: String, role: String, agent: String?) async throws -> HostContract.RoomRoles
    /// One room's routines, or every room's when `room` is nil.
    func roomRoutines(room: String?) async throws -> [HostContract.RoomRoutine]
    func roomRoutineSave(room: String, id: String?, role: String, name: String, task: String, schedule: RoutineScheduleDraft) async throws -> HostContract.RoomRoutine?
    /// nil after a remove.
    func roomRoutine(room: String, id: String, op: HostContract.RoomRoutineOp) async throws -> HostContract.RoomRoutine?
    func roomRoutineRuns(room: String, id: String, limit: Int64?) async throws -> [HostContract.RoomRoutineRun]
}

public extension HostClient {
    func roomRoles(room: String) async throws -> HostContract.RoomRoles {
        try await call(.roomRoles, HostContract.RoomRolesParams(room: room))
    }

    func setRoomRole(room: String, role: String, agent: String?) async throws -> HostContract.RoomRoles {
        // A taken role says `agent: null` outright rather than leaving the key out.
        struct Body: Encodable {
            var room: String
            var role: String
            var agent: String?
            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: Keys.self)
                try c.encode(room, forKey: .room)
                try c.encode(role, forKey: .role)
                try c.encode(agent, forKey: .agent)
            }
            enum Keys: String, CodingKey { case room, role, agent }
        }
        return try await call(.setRoomRole, Body(room: room, role: role, agent: agent), timeout: 60)
    }

    func roomRoutines(room: String?) async throws -> [HostContract.RoomRoutine] {
        let answer: HostContract.RoomRoutines = try await call(.roomRoutines, HostContract.RoomRoutinesParams(room: room))
        return answer.routines
    }

    func roomRoutineSave(room: String, id: String?, role: String, name: String, task: String, schedule: RoutineScheduleDraft) async throws -> HostContract.RoomRoutine? {
        let draft = HostContract.RoutineScheduleDraft(draft: try HostContract.JSONValue(encoding: schedule))
        let answer: HostContract.RoomRoutineAnswer = try await call(
            .roomRoutineSave, HostContract.RoomRoutineSaveParams(room: room, id: id, role: role, name: name, task: task, schedule: draft), timeout: 60)
        return answer.routine
    }

    func roomRoutine(room: String, id: String, op: HostContract.RoomRoutineOp) async throws -> HostContract.RoomRoutine? {
        let answer: HostContract.RoomRoutineAnswer = try await call(.roomRoutine, HostContract.RoomRoutineParams(room: room, id: id, op: op), timeout: 60)
        return answer.routine
    }

    func roomRoutineRuns(room: String, id: String, limit: Int64?) async throws -> [HostContract.RoomRoutineRun] {
        let answer: HostContract.RoomRoutineRuns = try await call(.roomRoutineRuns, HostContract.RoomRoutineRunsParams(room: room, id: id, limit: limit))
        return answer.runs
    }
}

extension HostClient: GroupRoutinesHost {}
