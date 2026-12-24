import Foundation
import Observation

/// One group room's roles and routines as the owner sees them. Reads both when Room info (or a routine's page) opens and
/// after every change; a role change re-renders from the answer, which is the room's whole role list. One change at a time:
/// a second tap while one is on its way throws a cancellation, which no screen shows.
@MainActor
@Observable
public final class GroupRoutinesStore {
    public let room: String
    public private(set) var roles: [HostContract.RoomRole] = []
    /// Whether the roles were read; false until they are, and on a host that has none.
    public private(set) var rolesKnown = false
    public private(set) var routines: [HostContract.RoomRoutine] = []
    /// nil until the host answered; false when it said group routines are not available yet: the Routines parts hide, the
    /// roles stay.
    public private(set) var routinesAvailable: Bool?
    public private(set) var loaded = false
    public private(set) var busy = false
    public var error: String?

    private let host: @MainActor () -> (any GroupRoutinesHost)?
    /// Bumped by every role change, so a read that began before it can't put the old list back.
    private var rolesEpoch = 0

    public init(room: String, host: @escaping @MainActor () -> (any GroupRoutinesHost)?) {
        self.room = room
        self.host = host
    }

    public var view: GroupRoles { GroupRoles(roles: roles, routines: routines, rolesKnown: rolesKnown) }

    /// The Routines section is there only once the host has said it keeps them.
    public var showsRoutines: Bool { routinesAvailable == true }

    public func routine(_ id: String) -> HostContract.RoomRoutine? { routines.first { $0.id == id } }

    public func load() async {
        guard let host = host() else { return }
        let epoch = rolesEpoch
        do {
            let answer = try await host.roomRoles(room: room)
            if epoch == rolesEpoch {
                roles = answer.roles
                rolesKnown = true
            }
        } catch {
            if !error.isCancellation, !GroupRoutines.isUnavailable(error) { self.error = error.localizedDescription }
        }
        await loadRoutines(host)
        loaded = true
    }

    private func loadRoutines(_ host: any GroupRoutinesHost) async {
        do {
            routines = try await host.roomRoutines(room: room).filter { $0.room == room }
            routinesAvailable = true
        } catch {
            if error.isCancellation { return }
            if GroupRoutines.isUnavailable(error) {
                routines = []
                routinesAvailable = false
            } else {
                self.error = error.localizedDescription
            }
        }
    }

    /// Gives `role` to `agent`, or takes it from whoever holds it (`agent` nil). Creates the role when it is new.
    public func setRole(_ role: String, agent: String?) async throws {
        guard !busy else { throw CancellationError() }
        guard let host = host() else { throw HostError.unreachable }
        busy = true
        defer { busy = false }
        error = nil
        rolesEpoch += 1
        let answer = try await host.setRoomRole(room: room, role: role, agent: agent)
        rolesEpoch += 1
        roles = answer.roles
        rolesKnown = true
        // The routines name their holder: read them again so a rename of who runs them shows.
        if routinesAvailable == true { await loadRoutines(host) }
    }

    /// Makes or changes a routine. `id` nil makes one: the caller keeps the id it saves under (`saved.id`) so a retry replaces.
    @discardableResult
    public func save(id: String?, role: String, name: String, task: String, schedule: RoutineScheduleDraft) async throws -> HostContract.RoomRoutine {
        guard !busy else { throw CancellationError() }
        guard let host = host() else { throw HostError.unreachable }
        busy = true
        defer { busy = false }
        error = nil
        guard let saved = try await host.roomRoutineSave(room: room, id: id, role: role, name: name, task: task, schedule: schedule) else {
            throw ScheduleError(message: "The computer has no answer")
        }
        adopt(saved)
        return saved
    }

    /// Pause, resume, run now or remove. Returns the routine after, nil after a remove.
    @discardableResult
    public func act(_ id: String, op: HostContract.RoomRoutineOp) async throws -> HostContract.RoomRoutine? {
        guard !busy else { throw CancellationError() }
        guard let host = host() else { throw HostError.unreachable }
        busy = true
        defer { busy = false }
        error = nil
        let after = try await host.roomRoutine(room: room, id: id, op: op)
        if let after { adopt(after) } else if op == .remove { routines.removeAll { $0.id == id } }
        return after
    }

    /// A routine's runs, newest first.
    public func runs(_ id: String, limit: Int64 = 30) async throws -> [HostContract.RoomRoutineRun] {
        guard let host = host() else { return [] }
        return try await host.roomRoutineRuns(room: room, id: id, limit: limit)
    }

    private func adopt(_ routine: HostContract.RoomRoutine) {
        if let index = routines.firstIndex(where: { $0.id == routine.id }) { routines[index] = routine } else { routines.append(routine) }
        routinesAvailable = true
    }
}
