import Foundation

// Wire types for inviting people (host methods `people`, `invites`, `createInvite`, `audit`;
// serve/host/src/api/people.rs) and the cloud's accept answer. Times are epoch milliseconds.
// Decoding is lenient: unknown fields are ignored and a role this version doesn't know is a guest.

/// What an invited person may do with one agent.
public enum InviteRole: String, Codable, CaseIterable, Sendable {
    case member, guest

    public init(from decoder: Decoder) throws {
        self = InviteRole(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .guest
    }

    public var title: String { self == .member ? "Member" : "Guest" }
}

public struct HostPersonDevice: Codable, Hashable, Sendable, Identifiable {
    public var key: String
    public var name: String?
    public var platform: String?
    public var lastSeenAt: Int64?
    public var connected: Bool?
    public var id: String { key }

    public var lastSeen: Date? { lastSeenAt.map { Date(timeIntervalSince1970: Double($0) / 1000) } }
}

/// One project with every group that gives it to the person: one row on their page, "via Run club, Crit".
public struct GroupProjectRow: Identifiable, Hashable, Sendable {
    public var project: String
    public var rooms: [String]
    public var id: String { project }
}

extension HostPerson {
    /// `groupProjects` folded to one row per project, in the order each project first appears.
    public var groupProjectRows: [GroupProjectRow] {
        var rows: [GroupProjectRow] = []
        for item in groupProjects {
            if let at = rows.firstIndex(where: { $0.project == item.project }) {
                if !rows[at].rooms.contains(item.roomName) { rows[at].rooms.append(item.roomName) }
            } else {
                rows.append(GroupProjectRow(project: item.project, rooms: [item.roomName]))
            }
        }
        return rows
    }
}

/// A project a person reaches through a group room, from `people`'s `groupProjects`. Read-only: the host derives it live
/// and it is never part of `projects` (the individual list the owner edits and `setPersonAccess` writes).
public struct HostGroupProject: Codable, Hashable, Sendable {
    public var project: String
    public var room: String
    public var roomName: String

    public init(project: String, room: String, roomName: String) {
        self.project = project
        self.room = room
        self.roomName = roomName
    }
}

/// One invited person, from `people`.
public struct HostPerson: Codable, Hashable, Sendable, Identifiable {
    public var personId: String
    public var name: String
    public var agents: [String: InviteRole]
    /// Agents everyone holds (the `*` row): counted as held, never edited per person. Empty from an older host.
    public var everyoneAgents: [String: InviteRole]
    public var projects: [String]
    /// Projects they hold through group rooms, shown "via <room>". Empty from an older host. Never written back.
    public var groupProjects: [HostGroupProject]
    public var joined: Bool
    public var openInvites: Int
    public var devices: [HostPersonDevice]
    /// Their bots join without waiting for the owner (`setAutoAllowBots`). False from an older host.
    public var autoBots: Bool
    /// The owner revoked them; Restore access undoes it. False from a host that doesn't say.
    public var revoked: Bool
    /// Their cloud account, once joined; links them to their person-chat contact. Nil from an older host or before they join.
    public var userId: String?
    /// The name the owner typed, when the person's own differs from it (`setPersonName` changes it). Nil from an older host.
    public var typedName: String?
    /// The word the room knows them by (a sender's, a member's), which their drawn face is seeded with. Nil from a host before photos.
    public var key: String?
    /// The hash of their profile photo (`roomPhoto`). Nil when the computer holds none it would give.
    public var photo: String?
    /// Which sky their drawn face is, 0 to 7, the same for everyone. Nil from a host that doesn't know their account.
    public var sky: Int?
    /// The chat apps they linked (telegram, discord, slack). Nil from a host that doesn't say.
    public var chats: [String]?
    public var id: String { personId }
    /// What seeds their drawn face in a group when the host names no sky.
    public var seed: String { key ?? userId ?? personId }
    /// The same outside a group: their account id.
    public var accountSeed: String { userId ?? seed }

    public init(personId: String, name: String, agents: [String: InviteRole] = [:], everyoneAgents: [String: InviteRole] = [:], projects: [String] = [], groupProjects: [HostGroupProject] = [],
                joined: Bool = false, openInvites: Int = 0, devices: [HostPersonDevice] = [], autoBots: Bool = false, revoked: Bool = false, userId: String? = nil, typedName: String? = nil, key: String? = nil, photo: String? = nil, sky: Int? = nil, chats: [String]? = nil) {
        self.personId = personId
        self.name = name
        self.agents = agents
        self.everyoneAgents = everyoneAgents
        self.projects = projects
        self.groupProjects = groupProjects
        self.joined = joined
        self.openInvites = openInvites
        self.devices = devices
        self.autoBots = autoBots
        self.revoked = revoked
        self.userId = userId
        self.typedName = typedName
        self.key = key
        self.photo = photo
        self.sky = sky
        self.chats = chats
    }

    private enum CodingKeys: String, CodingKey { case typedName, personId, name, agents, everyoneAgents, projects, groupProjects, joined, openInvites, devices, autoBots, revoked, userId, key, photo, sky, chats }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        personId = try c.decode(String.self, forKey: .personId)
        // An older host answers with an id when nobody typed a name. A name the owner typed may equal a readable id.
        name = PersonName.shown(try c.decodeIfPresent(String.self, forKey: .name))
        typedName = PersonName.usable(try c.decodeIfPresent(String.self, forKey: .typedName))
        agents = try c.decodeIfPresent([String: InviteRole].self, forKey: .agents) ?? [:]
        everyoneAgents = try c.decodeIfPresent([String: InviteRole].self, forKey: .everyoneAgents) ?? [:]
        projects = try c.decodeIfPresent([String].self, forKey: .projects) ?? []
        groupProjects = try c.decodeIfPresent([HostGroupProject].self, forKey: .groupProjects) ?? []
        joined = try c.decodeIfPresent(Bool.self, forKey: .joined) ?? false
        openInvites = try c.decodeIfPresent(Int.self, forKey: .openInvites) ?? 0
        devices = try c.decodeIfPresent([HostPersonDevice].self, forKey: .devices) ?? []
        autoBots = try c.decodeIfPresent(Bool.self, forKey: .autoBots) ?? false
        revoked = try c.decodeIfPresent(Bool.self, forKey: .revoked) ?? false
        userId = try c.decodeIfPresent(String.self, forKey: .userId)
        key = try c.decodeIfPresent(String.self, forKey: .key)
        photo = try c.decodeIfPresent(String.self, forKey: .photo)
        sky = try c.decodeIfPresent(Int.self, forKey: .sky)
        chats = try c.decodeIfPresent([String].self, forKey: .chats)
    }

    /// The most recent time any of their devices was seen.
    public var lastSeen: Date? { devices.compactMap(\.lastSeen).max() }
}

/// One invite, from `invites`.
public struct HostInvite: Codable, Hashable, Sendable, Identifiable {
    public var inviteId: String
    public var personId: String
    public var agents: [String: InviteRole]
    public var createdAt: Int64
    public var expiresAt: Int64
    public var usedAt: Int64?
    public var revokedAt: Int64?
    /// The group rooms this invite adds the person to, and whether each part is done. Nil from a host before rooms with people.
    public var rooms: [InviteRoom]?
    public var id: String { inviteId }

    public var expiry: Date { Date(timeIntervalSince1970: Double(expiresAt) / 1000) }

    /// Still waiting for the person: not used, not cancelled and not expired.
    public func isOpen(at now: Date = .now) -> Bool {
        usedAt == nil && revokedAt == nil && expiry > now
    }
}

/// One room an invite adds its person to; `done` once they joined it (or it can no longer happen).
public struct InviteRoom: Codable, Hashable, Sendable {
    public var room: String
    public var done: Bool
}

/// What `createInvite` returns.
public struct CreatedInvite: Codable, Hashable, Sendable {
    public var inviteId: String
    public var link: String
    public var expiresAt: Int64
    public var personId: String?

    public var expiry: Date { Date(timeIntervalSince1970: Double(expiresAt) / 1000) }
}

/// One request a non-owner made, from `audit`.
public struct AuditRow: Codable, Hashable, Sendable, Identifiable {
    public var id: Int64
    public var at: Int64
    public var personId: String
    public var method: String
    public var target: String?
    public var allowed: Bool

    public var time: Date { Date(timeIntervalSince1970: Double(at) / 1000) }
}

/// A member's new device asking to use this computer (`accessRequests`), as the owner's phone sees it: the computer
/// lists only members' requests to its other devices, and only those may be answered from here.
public struct MemberAccessRequest: Codable, Hashable, Sendable, Identifiable {
    public var requestId: String
    public var deviceName: String
    public var platform: String
    public var email: String?
    public var personId: String?
    /// The six digits the device shows, once it revealed them; Approve waits for it.
    public var code: String?
    public var expiresAt: Int64
    public var id: String { requestId }

    public init(requestId: String, deviceName: String, platform: String, email: String? = nil, personId: String? = nil,
                code: String? = nil, expiresAt: Int64) {
        self.requestId = requestId
        self.deviceName = deviceName
        self.platform = platform
        self.email = email
        self.personId = personId
        self.code = code
        self.expiresAt = expiresAt
    }

    /// "123 456", as the device shows it.
    public var spacedCode: String? {
        code.map { $0.count == 6 ? "\($0.prefix(3)) \($0.suffix(3))" : $0 }
    }
}
