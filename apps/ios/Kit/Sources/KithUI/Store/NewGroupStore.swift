import Foundation
import KithKit
import Observation

/// What the steps after Create ask of a computer; `HostClient` answers it, a fake does in tests.
public protocol NewGroupHost: Sendable {
    func people() async throws -> [HostPerson]
    func setPersonAccess(personId: String, agents: [String: InviteRole]?, projects: [String]?) async throws
    func addRoomPerson(room: String, person: String) async throws
    /// A link for somebody with no name yet, who joins `room` by opening it.
    func inviteNewPerson(to room: String, agents: [String: InviteRole]) async throws -> CreatedInvite
}

extension HostClient: NewGroupHost {
    public func inviteNewPerson(to room: String, agents: [String: InviteRole]) async throws -> CreatedInvite {
        try await createInvite(name: nil, personId: nil, agents: agents, rooms: [room])
    }
}

/// What is left to do after Create made a group: give each picked person the agents the row named, add that person, and
/// make the link for a new one. One step at a time, each remembered, so Try again repeats only what failed. Kept while the
/// app is open, and the link only here: it is a secret for one person.
@MainActor
@Observable
public final class NewGroupStore {
    public let room: String
    public private(set) var people: [Joining]
    public private(set) var invite: CreatedInvite?
    public private(set) var linkFailed: String?
    /// The link's sheet is open.
    public var showingLink = false
    /// The link was shared or copied, or the card that says nobody has it was closed.
    public private(set) var linkDone = false
    public private(set) var busy = false

    private let agents: [RoomAgent]
    /// The role a new person gets by the link, nil for no link.
    private var link: InviteRole?
    private let host: @MainActor () async throws -> any NewGroupHost
    private let hostName: @MainActor () -> String
    private let changed: @MainActor () async -> Void

    /// `changed` re-reads who is in the group, after every run.
    public init(room: String, people: [HostPerson], agents: [RoomAgent], roles: [String: InviteRole], link: InviteRole?,
                host: @escaping @MainActor () async throws -> any NewGroupHost, hostName: @escaping @MainActor () -> String,
                changed: @escaping @MainActor () async -> Void = {}) {
        self.room = room
        self.agents = agents
        self.people = NewGroupLogic.joining(people, agents: agents, roles: roles)
        self.link = link
        self.host = host
        self.hostName = hostName
        self.changed = changed
    }

    public var card: NotInCard? { NewGroupLogic.notInCard(people, linkFailed: linkFailed) }
    /// The link was closed without Share or Copy.
    public var linkWaiting: CreatedInvite? { card == nil && !showingLink && !linkDone ? invite : nil }

    /// Every step not done yet: the first run, and Try again. The group is `room`: nobody is added to any other.
    public func run() async {
        guard !busy else { return }
        busy = true
        for i in people.indices where people[i].step != .joined { await join(i) }
        if let link, invite == nil { await makeLink(link) }
        busy = false
        await changed()
    }

    /// Closing the card removes and cancels nothing: Edit group adds whoever isn't in.
    public func dismiss() {
        guard !busy else { return }
        people.removeAll { $0.failed != nil }
        if linkFailed != nil { link = nil }
        linkFailed = nil
    }

    public func finishLink() { linkDone = true }

    private func join(_ i: Int) async {
        do {
            let host = try await host()
            if people[i].step == .give {
                // What the person holds now: a save replaces the whole list, so an old copy could take an agent back.
                guard let now = try await host.people().first(where: { $0.personId == people[i].personId }) else {
                    throw RoomPeopleError("This person is not on this computer any more.")
                }
                if let roles = NewGroupLogic.rolesToGive(now, people[i]) {
                    try await host.setPersonAccess(personId: now.personId, agents: roles, projects: nil)
                }
                people[i].step = .add
            }
            try await host.addRoomPerson(room: room, person: people[i].personId)
            people[i].step = .joined
            people[i].failed = nil
        } catch {
            people[i].failed = reason(error)
        }
    }

    private func makeLink(_ role: InviteRole) async {
        do {
            invite = try await host().inviteNewPerson(to: room, agents: Dictionary(uniqueKeysWithValues: agents.map { ($0.id, role) }))
            linkFailed = nil
            showingLink = true
        } catch {
            linkFailed = reason(error)
        }
    }

    /// Kith's own words for a refusal; a computer that said nothing is named.
    private func reason(_ error: Error) -> String {
        if let error = error as? RoomPeopleError { return error.message }
        if let error = error as? HostError, !error.isTransient { return error.localizedDescription }
        return "\(hostName()) didn't answer."
    }
}

extension BotStore {
    /// Whether people can be picked while a group is made: the owner, on a computer that knows the request id.
    var picksPeopleInNewGroup: Bool {
        #if DEBUG
        if DemoScreens.name?.hasPrefix("room-new") == true { return true }
        #endif
        return isOwner && hello?.newGroupPeople == true
    }

    /// Runs the steps for a group Create just made; `newGroups` keeps them for its chat.
    func startNewGroup(_ room: String, people: [HostPerson], agents: [RoomAgent], roles: [String: InviteRole], link: InviteRole?) {
        let made = NewGroupStore(room: room, people: people, agents: agents, roles: roles, link: link, host: { [weak self] in
            guard let self else { throw CancellationError() }
            return try await ready()
        }, hostName: { [weak self] in self?.hostName ?? "" }, changed: { [weak self] in await self?.refreshRoomPeople(room) })
        newGroups[room] = made
        Task { await made.run() }
    }
}

extension PeopleStore {
    /// The people a new group is picked from: the demo shot gets made-up ones, nothing talks to a host.
    static func forNewGroup(_ store: BotStore) -> PeopleStore {
        #if DEBUG
        if DemoScreens.name?.hasPrefix("room-new") == true { return .demoNewGroup() }
        #endif
        return PeopleStore(store: store)
    }
}
