import Foundation

/// What the phone says about the roles and routines of a group room. The host owns both (serve/contract/host: roomRoles,
/// setRoomRole, roomRoutines and the calls after it); this only reads them into the words the screens use.
public enum GroupRoutines {
    /// What the host answers to the routine calls until it keeps group routines (an older host, or one before that part
    /// landed). The app then hides the Routines parts and keeps Roles.
    public static let unavailableText = "Group routines are not available yet"

    /// The host has no group routines yet: its own text for it, or a host that doesn't know the method.
    public static func isUnavailable(_ error: Error) -> Bool {
        if KithScheduleListing.isUnknownMethod(error) { return true }
        return error.localizedDescription.localizedCaseInsensitiveContains(unavailableText)
    }

    /// A role's id is its name trimmed and lowercased (names are unique whatever their case).
    public static func roleId(_ name: String) -> String {
        name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    /// A role the host doesn't list (nobody holds it) has only its id: said as a name.
    public static func roleName(_ id: String) -> String {
        id.prefix(1).uppercased() + id.dropFirst()
    }

    /// "Ben and Mia", "Ben, Mia and Cy".
    public static func names(_ names: [String]) -> String {
        switch names.count {
        case 0: ""
        case 1: names[0]
        default: names.dropLast().joined(separator: ", ") + " and " + names[names.count - 1]
        }
    }

    /// The last line of the new-routine sheet: where it posts and who sees it. `firstRun` is the host's reading of the
    /// schedule, already said ("Fri 18 Dec, 17:00").
    public static func postsLine(room: String, people: [String], firstRun: String?) -> String {
        var line = "Posts in \(room)"
        line += people.isEmpty ? "." : ", where \(names(people)) see\(people.count == 1 ? "s" : "") it."
        if let firstRun { line += " First run \(firstRun)." }
        return line
    }
}

/// A room's roles and routines read together: who holds what, and which role has no holder.
public struct GroupRoles: Hashable, Sendable {
    public var roles: [HostContract.RoomRole]
    public var routines: [HostContract.RoomRoutine]
    /// Whether `roles` was read. Until then a routine's own `holder` is all there is to go by.
    public var rolesKnown: Bool

    public init(roles: [HostContract.RoomRole] = [], routines: [HostContract.RoomRoutine] = [], rolesKnown: Bool = true) {
        self.roles = roles
        self.routines = routines
        self.rolesKnown = rolesKnown
    }

    /// The agent that holds a role now. The role list is the fresher word (a setRoomRole answer is the whole list); a
    /// role it does not list has nobody, since the host lists only the roles someone holds.
    public func holder(of role: String) -> String? {
        let id = GroupRoutines.roleId(role)
        if let listed = roles.first(where: { $0.id == id }) { return listed.holder }
        if rolesKnown { return nil }
        return routines.first { $0.role == id }?.holder
    }

    public func holder(of routine: HostContract.RoomRoutine) -> String? {
        rolesKnown ? holder(of: routine.role) : routine.holder
    }

    public func name(of role: String) -> String {
        let id = GroupRoutines.roleId(role)
        return roles.first { $0.id == id }?.name ?? GroupRoutines.roleName(id)
    }

    /// The roles an agent holds, in the host's order (lead first).
    public func held(by agent: String) -> [HostContract.RoomRole] {
        roles.filter { $0.holder == agent }
    }

    /// The line under an agent's name in the group: "Lead", "Lead, Researcher". nil when it holds none.
    public func roleLine(for agent: String) -> String? {
        let held = held(by: agent)
        return held.isEmpty ? nil : held.map(\.name).joined(separator: ", ")
    }

    /// Roles a routine needs and nobody holds, one each, in the order the routines were made. The host lists only held
    /// roles, so these are known from the routines.
    public var emptyRoles: [String] {
        var seen = Set<String>()
        return routines.compactMap { routine in
            guard holder(of: routine) == nil, seen.insert(routine.role).inserted else { return nil }
            return routine.role
        }
    }

    /// Every role a person can choose: the held ones, then the empty ones.
    public var choosable: [GroupRole] {
        roles.map { GroupRole(id: $0.id, name: $0.name, holder: $0.holder, reserved: $0.reserved) }
            + emptyRoles.filter { id in !roles.contains { $0.id == id } }
            .map { GroupRole(id: $0, name: GroupRoutines.roleName($0), holder: nil, reserved: false) }
    }

    public func routines(of role: String) -> [HostContract.RoomRoutine] {
        let id = GroupRoutines.roleId(role)
        return routines.filter { $0.role == id }
    }

    /// "1 routine", "2 routines", "No routines".
    public func routineCount(of role: String) -> String {
        switch routines(of: role).count {
        case 0: "No routines"
        case 1: "1 routine"
        case let n: "\(n) routines"
        }
    }

    /// The line under a routine's title: "Lead · done 3 d ago", "Researcher · paused", "Nobody is Researcher".
    public func rowLine(_ routine: HostContract.RoomRoutine, now: Date = .now) -> GroupRoutineLine {
        let role = name(of: routine.role)
        func line(_ text: String, warning: Bool = false, dimmed: Bool = false) -> GroupRoutineLine {
            GroupRoutineLine(text: text, warning: warning, dimmed: dimmed)
        }
        if holder(of: routine) == nil { return line("Nobody is \(role)", warning: true) }
        if routine.paused { return line("\(role) · paused", dimmed: true) }
        if let last = routine.lastRun {
            let when = KithSchedule.ago(Date(timeIntervalSince1970: Double(last.at) / 1000), now: now)
            switch last.state {
            case .running: return line("\(role) · running now")
            case .queued: return line("\(role) · waiting to start")
            case .done: return line("\(role) · done \(when)")
            case .failed: return line("\(role) · failed \(when)", warning: true)
            case .interrupted: return line("\(role) · interrupted \(when)", warning: true)
            case .stopped: return line("\(role) · stopped \(when)")
            default: return line("\(role) · skipped \(when)")
            }
        }
        if let next = routine.nextAt {
            let date = Date(timeIntervalSince1970: Double(next) / 1000)
            if date > now { return line("\(role) · next \(KithSchedule.nextWord(date, now: now))") }
        }
        return line("\(role) · never run")
    }

    /// The routine page's Who row, second line: "lab has it now" or "Nobody now". `agentName` is the holder's name.
    public func whoLine(role: String, agentName: (String) -> String) -> String {
        holder(of: role).map { "\(agentName($0)) has it now" } ?? "Nobody now"
    }
}

/// A role to choose from: held, or known only from a routine that needs it (no holder).
public struct GroupRole: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var holder: String?
    /// Lead: it goes through the room's lead rules, so it is handed over but not removed here.
    public var reserved: Bool

    public init(id: String, name: String, holder: String?, reserved: Bool) {
        self.id = id
        self.name = name
        self.holder = holder
        self.reserved = reserved
    }

    /// Whether a tap on the role's row on `agent`'s page does something: gives the role, or takes back one it holds.
    /// Lead is not taken back there: that would leave the room with no lead.
    public func canToggle(for agent: String) -> Bool {
        !(reserved && holder == agent)
    }
}

public struct GroupRoutineLine: Hashable, Sendable {
    public var text: String
    public var warning: Bool
    public var dimmed: Bool
}

public extension HostContract.RoomRoutineRun {
    /// One run in the page's Last runs: the agent that ran it and how it went ("lab", "lab · running", "Skipped · no
    /// Researcher"). `role` names the role it ran for. The host gives a run no length, so none is said.
    func words(agentName: String?, role: String) -> (text: String, warning: Bool) {
        let who = agentName ?? "No agent"
        switch state {
        case .done: return (who, false)
        case .running: return ("\(who) · running", false)
        case .queued: return ("Waiting to start", false)
        case .failed: return ("\(who) · failed", true)
        case .interrupted: return ("\(who) · interrupted", true)
        case .stopped: return ("\(who) · stopped", false)
        default: return (agent == nil ? "Skipped · no \(role)" : "Skipped", false)
        }
    }
}

public extension HostContract.JSONValue {
    /// Any encodable thing as JSON: the app's schedule draft as the contract's free-form `draft`.
    init<T: Encodable>(encoding value: T) throws {
        self = try JSONDecoder().decode(HostContract.JSONValue.self, from: JSONEncoder().encode(value))
    }
}

public extension HostContract.RoomRoutine {
    /// The routine as an agent's routine, for its picture and its When in words (tile, cadence): the schedule rows share
    /// the shapes of kithInfo's. nil if the host's schedule can't be read that way.
    var asSchedule: KithSchedule? {
        struct Shape: Encodable {
            var id: String
            var cron: String?
            var trigger: HostContract.JSONValue?
            var name: String
            var tz: String?
            var task: String
            var paused: Bool
            var lastRun: Int64?
            var nextRun: Int64?
            private enum CodingKeys: String, CodingKey { case id, cron, trigger, name, tz, task, paused, lastRun = "last_run", nextRun = "next_run" }
        }
        let shape = Shape(id: id, cron: schedule.cron, trigger: schedule.trigger, name: name, tz: schedule.tz, task: task, paused: paused,
                          lastRun: lastRun?.at, nextRun: nextAt)
        guard let data = try? JSONEncoder().encode(shape) else { return nil }
        return try? JSONDecoder().decode(KithSchedule.self, from: data)
    }
}
