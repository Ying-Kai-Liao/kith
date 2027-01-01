import KithKit
import Foundation

/// What a Crew row is, for the chips.
public enum CrewRowKind: Equatable, Sendable {
    case agent
    /// A group room.
    case group
    /// A room on a computer joined by invite: shared with the person who owns it.
    case team
    /// A person from the people store.
    case person
}

/// The chips above Crew: All, People, Agents, Groups.
public enum CrewFilter: String, CaseIterable, Sendable {
    case all = "All"
    case people = "People"
    case agents = "Agents"
    case groups = "Groups"

    public var title: String { rawValue }

    public func shows(_ kind: CrewRowKind) -> Bool {
        switch self {
        case .all: true
        case .people: kind == .person || kind == .team
        case .agents: kind == .agent
        case .groups: kind == .group
        }
    }

    /// Whether the chat rows of contacts no host person claims (code contacts, the inviter) are listed under this chip.
    public var showsContactChats: Bool { self == .all || self == .people }

    /// The chips to offer. A guest account (joined by invite only) has no people store, so no People chip.
    public static func available(hasPeople: Bool) -> [CrewFilter] {
        hasPeople ? allCases : allCases.filter { $0 != .people }
    }

    /// Ids kept by the filter, in their given order. Pins don't exempt a row: a pinned agent is hidden under People.
    public static func apply(_ filter: CrewFilter, to ids: [String], kind: (String) -> CrewRowKind?) -> [String] {
        ids.filter { id in kind(id).map(filter.shows) ?? false }
    }
}

/// One person row of Crew, from the people store of an owned computer. Not a room: tapping it opens the person.
public struct CrewPerson: Identifiable, Equatable, Sendable {
    public var computerId: ComputerID
    public var person: HostPerson
    /// Agent id -> display name, from the computer's bots; an id with no entry reads capitalised.
    public var agentNames: [String: String]

    public init(computerId: ComputerID, person: HostPerson, agentNames: [String: String] = [:]) {
        self.computerId = computerId
        self.person = person
        self.agentNames = agentNames
    }

    public static func rowId(computerId: ComputerID, personId: String) -> String { "person/\(computerId)/\(personId)" }

    public var id: String { Self.rowId(computerId: computerId, personId: person.personId) }

    /// Their latest sign of life: the newest device seen. Zero when they never connected (sorts last).
    public var lastAt: Int64 { suspended ? 0 : person.devices.compactMap(\.lastSeenAt).max() ?? 0 }

    public var suspended: Bool { person.revoked }

    public var orderItem: CrewOrderItem {
        CrewOrderItem(id: id, pinned: false, position: 0, lastAt: lastAt, isPerson: true)
    }

    public var rowModel: CrewRowModel {
        // Who they use, not a count; no time, since last seen is not a message and must not read like one.
        let names = person.agents.keys.sorted().map { agentNames[$0] ?? AgentName.capitalised($0) }
        let listed = names.count > 2 ? names.prefix(2).joined(separator: ", ") + " and \(names.count - 2) more"
            : names.joined(separator: " and ")
        let status = suspended ? "Removed" : names.isEmpty ? "No agents yet" : "Uses " + listed
        // The dimmed row and "Removed" already say it; a removed person sorts last.
        let trailing: String? = nil
        return CrewRowModel(id: id, shape: .person(personId: person.accountSeed, name: person.name), name: person.name, trailing: trailing, status: status,
                            dimmed: suspended)
    }

    /// Everyone from several computers' people lists, each record once (two records of one name stay two rows).
    /// Someone who hasn't joined yet is a pending invite, not a person.
    public static func rows(_ lists: [(ComputerID, [HostPerson])], agentNames: [ComputerID: [String: String]] = [:]) -> [CrewPerson] {
        lists.flatMap { computerId, people in
            people.filter(\.joined).map { CrewPerson(computerId: computerId, person: $0, agentNames: agentNames[computerId] ?? [:]) }
        }
    }
}
