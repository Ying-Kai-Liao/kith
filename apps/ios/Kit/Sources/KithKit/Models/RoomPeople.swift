import Foundation

// People in a group room (designer SPEC "Rooms with people"; the same rules as the desktop's shared/room-people.ts):
// who can open the room, what the owner has to fix, the add picker's groups, the hidden-message marker and the invite
// sheet's room switches. Pure; no host calls here.

/// A room's agent: the Kith agent behind one of its member bots (`id` is the agent name roles are keyed by).
public struct RoomAgent: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

public typealias RoomStay = HostContract.RoomPerson

/// Why a group takes no people: an outside bot is in it, or no agent is.
public enum RoomBlock: Hashable, Sendable {
    case outsideBot(String)
    case noAgents

    public func text(room: String) -> String {
        switch self {
        case let .outsideBot(name): "People can't join a room with an outside bot. Remove \(name) from \(room) first."
        case .noAgents: "Add an agent to \(room) first."
        }
    }
}

public struct NeedsKaiRow: Hashable, Sendable, Identifiable {
    public enum Kind: Hashable, Sendable { case missing, revoked }
    public var personId: String
    public var name: String
    public var kind: Kind
    public var missing: [RoomAgent]
    public var id: String { personId }
}

public struct PickerRow: Hashable, Sendable, Identifiable {
    public var person: HostPerson
    public var missing: [RoomAgent]
    /// Has accepted the invite; false means the add waits for it.
    public var accepted: Bool
    public var id: String { person.personId }
}

public struct InvitedRow: Hashable, Sendable, Identifiable {
    public enum State: Hashable, Sendable { case waiting, accepted, ranOut }
    public var invite: HostInvite
    public var name: String
    public var state: State
    public var missing: [RoomAgent]
    public var id: String { invite.inviteId }
}

public enum RoomPeopleLogic {
    /// The two confirms of a group's People section. `name` is what the row shows, nil when there is none; "A guest"
    /// reads as "this person" here, where it would pass for a name.
    public static func removeTitle(_ name: String?, group: String) -> String { "Remove \(PersonName.mention(name ?? "")) from \(group)?" }

    public static func removeMessage(_ name: String?, group: String) -> String {
        let who = PersonName.mention(name ?? "")
        return "\(PersonName.sentence(name ?? "")) stops seeing \(group) now. If you add \(who) again, \(who) sees only what's said from then on."
    }

    public static func cancelInviteTitle(_ name: String?) -> String { "Cancel \(PersonName.mention(name ?? ""))'s invite?" }

    public static func cancelInviteMessage(_ name: String?, group: String) -> String {
        "The link stops working. \(PersonName.sentence(name ?? "")) won't join \(group)."
    }

    /// Splits a room's member ids into its Kith agents and whatever is outside (an id with no agent behind it, a bot guest).
    public static func parts(members: [String], find: (String) -> Bot?, outsideName: (String) -> String) -> (agents: [RoomAgent], outside: [String]) {
        var agents: [RoomAgent] = []
        var outside: [String] = []
        for id in members {
            if let bot = find(id), let agent = bot.hqAgent, !agent.isEmpty, bot.botGuest == nil {
                if !agents.contains(where: { $0.id == agent }) { agents.append(RoomAgent(id: agent, name: bot.name)) }
            } else {
                outside.append(find(id)?.name ?? outsideName(id))
            }
        }
        return (agents, outside)
    }

    public static func block(agents: [RoomAgent], outside: [String]) -> RoomBlock? {
        if let first = outside.first { return .outsideBot(first) }
        return agents.isEmpty ? .noAgents : nil
    }

    public static func holds(_ person: HostPerson, _ agent: String) -> Bool { person.agents[agent] != nil || person.everyoneAgents[agent] != nil }

    public static func missing(_ person: HostPerson, agents: [RoomAgent]) -> [RoomAgent] { agents.filter { !holds(person, $0.id) } }

    public static func openStay(_ stays: [RoomStay], person: String) -> RoomStay? {
        stays.first { $0.person == person && $0.leftGen == nil }
    }

    public static func joined(_ names: [String]) -> String {
        switch names.count {
        case 0: ""
        case 1: names[0]
        case 2: "\(names[0]) and \(names[1])"
        default: names.dropLast().joined(separator: ", ") + " and " + names[names.count - 1]
        }
    }

    /// Under someone in the group who lacks some of its agents: "Can't use finance".
    public static func cantUseLine(_ missing: [RoomAgent]) -> String {
        "Can't use \(missing.count >= 3 ? "\(missing.count) of the agents here" : joined(missing.map(\.name)))"
    }

    /// The button beside it: "Give finance", or "Give 3 agents".
    public static func giveLabel(_ missing: [RoomAgent]) -> String {
        "Give \(missing.count == 1 ? missing[0].name : "\(missing.count) agents")"
    }

    /// Open stays that can't open the room right now: the decisions on top of the People list. One agent of the room is
    /// enough for the host (serve/host/src/chat/room_people.rs `seated`), so only a revoked person and one who has none
    /// of them are here.
    public static func needsKai(stays: [RoomStay], people: [HostPerson], agents: [RoomAgent]) -> [NeedsKaiRow] {
        stays.compactMap { stay in
            guard stay.leftGen == nil, let person = people.first(where: { $0.personId == stay.person }) else { return nil }
            if person.revoked { return NeedsKaiRow(personId: person.personId, name: person.name, kind: .revoked, missing: []) }
            let lacking = missing(person, agents: agents)
            return lacking.isEmpty || lacking.count < agents.count ? nil : NeedsKaiRow(personId: person.personId, name: person.name, kind: .missing, missing: lacking)
        }
    }

    /// People with an open stay who can open the room; one may still lack some of its agents (`missing`).
    public static func inTheRoom(stays: [RoomStay], people: [HostPerson], agents: [RoomAgent]) -> [HostPerson] {
        let stuck = Set(needsKai(stays: stays, people: people, agents: agents).map(\.personId))
        return stays.compactMap { stay in
            guard stay.leftGen == nil, !stuck.contains(stay.person) else { return nil }
            return people.first { $0.personId == stay.person }
        }
    }

    /// People whose every stay here is closed: collapsed under "Earlier".
    public static func earlier(stays: [RoomStay], people: [HostPerson]) -> [HostPerson] {
        var seen = Set<String>()
        var out: [HostPerson] = []
        for stay in stays where seen.insert(stay.person).inserted {
            if openStay(stays, person: stay.person) != nil { continue }
            if let person = people.first(where: { $0.personId == stay.person }), !person.revoked { out.append(person) }
        }
        return out
    }

    /// Invites whose part for this room isn't done: one row per person, their newest invite.
    public static func invitedRows(invites: [HostInvite], people: [HostPerson], room: String, agents: [RoomAgent], now: Date = .now) -> [InvitedRow] {
        var rows: [String: InvitedRow] = [:]
        var order: [String] = []
        for invite in invites.sorted(by: { $0.createdAt > $1.createdAt }) {
            guard let part = invite.rooms?.first(where: { $0.room == room }), !part.done, rows[invite.personId] == nil else { continue }
            let person = people.first { $0.personId == invite.personId }
            let state: InvitedRow.State = invite.revokedAt != nil || (invite.usedAt == nil && invite.expiry <= now) ? .ranOut : invite.usedAt != nil ? .accepted : .waiting
            rows[invite.personId] = InvitedRow(invite: invite, name: person?.name ?? invite.personId, state: state, missing: person.map { missing($0, agents: agents) } ?? [])
            order.append(invite.personId)
        }
        return order.compactMap { rows[$0] }
    }

    /// The add picker: invited people not revoked and not in the room now, split by whether they hold every room agent.
    public static func pickerGroups(people: [HostPerson], stays: [RoomStay], agents: [RoomAgent]) -> (canJoin: [PickerRow], needsAccess: [PickerRow]) {
        var canJoin: [PickerRow] = []
        var needsAccess: [PickerRow] = []
        for person in people where !person.revoked && openStay(stays, person: person.personId) == nil {
            let lacking = missing(person, agents: agents)
            let row = PickerRow(person: person, missing: lacking, accepted: person.joined)
            if lacking.isEmpty { canJoin.append(row) } else { needsAccess.append(row) }
        }
        return (canJoin, needsAccess)
    }

    /// Roles to save to give a person agents: what they hold already, plus these.
    public static func grantRoles(_ person: HostPerson, given: [String: InviteRole]) -> [String: InviteRole] {
        person.agents.merging(given) { _, new in new }
    }

    /// The line above the owner's box, nil when nothing is wrong. Only a revoked person silences a room, for every agent.
    /// Someone who lacks an agent does not: it still answers the owner, and they read the answer (the host's
    /// `an_agent_somebody_in_the_group_lacks_still_answers_the_owner`).
    public static func wontAnswerLine(_ rows: [NeedsKaiRow]) -> String? {
        let revoked = rows.filter { $0.kind == .revoked }.map(\.name)
        return revoked.isEmpty ? nil : "No agent answers here while \(joined(revoked))'s access is revoked."
    }

    /// The invite sheet's Rooms group: a room is on only while every agent it needs is switched on above.
    public static func roomNeeds(_ roomAgents: [RoomAgent], roles: [String: InviteRole]) -> [RoomAgent] { roomAgents.filter { roles[$0.id] == nil } }

    public static func followAgents(ticked: [String], rooms: [(id: String, agents: [RoomAgent])], roles: [String: InviteRole]) -> [String] {
        ticked.filter { id in rooms.first(where: { $0.id == id }).map { roomNeeds($0.agents, roles: roles).isEmpty } ?? false }
    }

    /// "Mia joins Studio when Mia accepts."
    public static func inviteJoinsLine(name: String, rooms: [String]) -> String? {
        rooms.isEmpty ? nil : "\(PersonName.sentence(name)) joins \(joined(rooms)) when \(PersonName.mention(name)) accepts."
    }

    /// Settings: rooms a person is in whose agents they would no longer all hold after the change.
    public static func closingRooms(person: HostPerson, newRoles: [String: InviteRole], inRooms: [(room: String, name: String, agents: [RoomAgent])]) -> [(room: String, name: String, lost: [RoomAgent])] {
        inRooms.compactMap { r in
            let lost = r.agents.filter { newRoles[$0.id] == nil && person.everyoneAgents[$0.id] == nil }
            return lost.isEmpty ? nil : (r.room, r.name, lost)
        }
    }

    // MARK: the chat

    /// The names a message is marked "From before <names> joined" for: only below that person's join line.
    public static func hiddenFromNames(_ entry: Entry, stays: [RoomStay], nameOf: (String) -> String) -> [String] {
        (entry.data.hiddenFrom ?? []).filter { id in stays.contains { $0.person == id && entry.seq > $0.joinedGen } }.map(nameOf)
    }

    public static func hiddenMarkerText(_ names: [String]) -> String {
        names.count > 2 ? "Hidden from \(names.count) people" : "From before \(joined(names)) joined"
    }

    public static func hiddenMarkerHelp(_ names: [String], agent: String?) -> String {
        agent.map { "\($0) started this answer before \(joined(names)) joined, so it was written with your access. Only you see it." } ?? "Only you see this."
    }

    public static func isPersonNotice(_ entry: Entry) -> Bool {
        entry.kind == "notice" && (entry.data.notice == "personJoined" || entry.data.notice == "personLeft")
    }

    /// The name a join or leave line says.
    public static func noticeName(_ entry: Entry, known: (String) -> String? = { _ in nil }) -> String {
        let person = entry.data.person
        return PersonName.shown(person?.id.flatMap(known), sent: person?.name, id: person?.id)
    }

    /// "1 person", "3 people".
    public static func peopleCount(_ n: Int) -> String { n == 1 ? "1 person" : "\(n) people" }

    /// The join divider's words, and the muted second line on the room's first join.
    public static func joinLines(_ entry: Entry, firstJoin: Bool, known: (String) -> String? = { _ in nil }) -> [String] {
        let name = noticeName(entry, known: known)
        if entry.data.notice == "personLeft" { return ["\(name) left"] }
        return firstJoin ? ["\(name) joined · sees messages from here", "Agents now answer only when @'d."] : ["\(name) joined · sees messages from here"]
    }

    public static func isFirstJoin(_ entry: Entry, in entries: [Entry]) -> Bool {
        !entries.contains { $0.data.notice == "personJoined" && $0.seq < entry.seq }
    }

    /// "Jasmine, coder, video": the people in the owner's room by first name (never the owner, who is reading it), then
    /// the agents (`agents` is their names already joined; empty when the room has none).
    public static func ownerSubtitle(people: [String], agents: String) -> String {
        (people.map(PersonName.first) + (agents.isEmpty ? [] : [agents])).joined(separator: ", ")
    }

    /// The waiting notice PR C writes ("<agent> is waiting for the owner to answer a card."): the agent's name, else nil.
    public static func waitingAgent(_ entry: Entry) -> String? {
        guard entry.kind == "notice", let text = entry.data.text else { return nil }
        let suffix = " is waiting for the owner to answer a card."
        return text.hasSuffix(suffix) ? String(text.dropLast(suffix.count)) : nil
    }

    /// The viewer's own message a "didn't answer" line is about: the newest of theirs above it (the host names none).
    public static func unansweredTrigger(_ entry: Entry, in entries: [Entry]) -> Entry? {
        guard let at = entries.firstIndex(where: { $0.id == entry.id }) else { return nil }
        return entries[..<at].last { $0.kind == "user" && $0.data.sender == nil && ($0.data.hiddenFrom ?? []).isEmpty && $0.data.status != "cancelled" }
    }
}

/// An invited person's side (SPEC §8-§10): their rooms read as groups in the roster, with the two opening lines, an
/// "Asked <agent>" line and one neutral closed state.
public enum MemberRoomLogic {
    /// A group-shaped bot for a room in `myRooms` (the app has no member bots for it; its agents are `MyRoom.agents`).
    public static func bot(for room: HostContract.MyRoom, lastAt: Int64? = nil, lastMessage: String? = nil) -> Bot? {
        struct Seed: Encodable { var id: String; var kind = "group"; var name: String; var members: [String] = []; var lastAt: Int64?; var lastMessage: String?; var unread: Int; var unreadPeople: Int? }
        // `unread` is absent from a host before it: no badge.
        guard let data = try? JSONEncoder().encode(Seed(id: room.id, name: room.name, lastAt: lastAt, lastMessage: lastMessage, unread: Int(room.unread ?? 0), unreadPeople: room.unreadPeople.map(Int.init))) else { return nil }
        return try? JSONDecoder().decode(Bot.self, from: data)
    }

    /// The rooms that went away between two lists: closed for the person, their cache dropped.
    public static func closed(before: Set<String>, after: [HostContract.MyRoom]) -> Set<String> {
        before.subtracting(after.map(\.id))
    }

    /// The rooms a launch may have cached: the ones kept with their stay, and a group bot with no agent or member behind it
    /// (a cache from before rooms were kept). The first fresh list closes whichever it does not name.
    public static func cachedRoomIds(restored: [String], bots: [Bot]) -> Set<String> {
        Set(restored).union(bots.filter { $0.isGroup && $0.hqAgent == nil && $0.members.isEmpty }.map(\.id))
    }

    /// The host refused the call because the stay is over (403/404), as opposed to a link that dropped.
    public static func isClosedRefusal(_ error: Error) -> Bool {
        guard case let HostError.http(status, _) = error else { return false }
        return status == 403 || status == 404
    }

    /// What a person calls the owner when the host (before `ownerName`) sent no name.
    public static let ownerLabel = "the owner"

    /// The owner's name from a room of `myRooms`; "the owner" when the host sent none.
    public static func ownerName(_ room: HostContract.MyRoom?) -> String {
        PersonName.usable(room?.ownerName) ?? ownerLabel
    }

    /// The Leave confirmation, shared by the room info page and the ••• menu.
    public static func leaveTitle(room: String) -> String { "Leave \(room)?" }
    public static func leaveMessage(room: String, owner: String) -> String { "You stop seeing \(room). \(capitalized(owner)) can add you again." }

    public static func capitalized(_ s: String) -> String { s.prefix(1).uppercased() + s.dropFirst() }

    public static func startLines(room: String, owner: String = ownerLabel) -> [String] { ["You see \(room) from when \(owner) added you.", "\(capitalized(owner)) sees everything said here."] }

    /// A room's agent names. A host before `agentList` sends only `agents` (names); both shapes read the same.
    public static func agentNames(_ room: HostContract.MyRoom) -> [String] {
        if let list = room.agentList, !list.isEmpty { return list.map(\.name) }
        return room.agents
    }

    /// An agent's name from the person's rooms, by the bot id a reply carries as its author.
    public static func agentName(in rooms: some Collection<HostContract.MyRoom>, id: String) -> String? {
        for room in rooms { if let hit = room.agentList?.first(where: { $0.id == id }) { return hit.name } }
        return nil
    }

    /// A cached room whose stay differs from the list's (or that no stay was kept for): its messages belong to an earlier stay.
    public static func stayChanged(known: HostContract.MyRoom?, fresh: HostContract.MyRoom) -> Bool { known?.stay != fresh.stay }

    public static func closedLine(room: String) -> String { "You're no longer in \(room)." }

    /// Whether `text` @-mentions `agent` as a whole word ("@planner" but not "@planners" or "me@planner").
    public static func mentions(_ text: String, agent: String) -> Bool {
        let text = text.lowercased()
        let tag = "@" + agent.lowercased()
        var from = text.startIndex
        while let r = text.range(of: tag, range: from..<text.endIndex) {
            let before = r.lowerBound == text.startIndex || text[text.index(before: r.lowerBound)].isWhitespace
            let after = r.upperBound == text.endIndex || !(text[r.upperBound].isLetter || text[r.upperBound].isNumber || text[r.upperBound] == "-")
            if before && after { return true }
            from = r.upperBound
        }
        return false
    }

    /// "Asked planner" under the person's newest message that @'d an agent, until an agent reply lands after it.
    public static func askedLine(entries: [Entry], agents: [String]) -> String? {
        for e in entries.reversed() {
            if e.kind == "agent" { return nil }
            guard e.kind == "user" else { continue }
            let asked = agents.filter { mentions(e.data.text ?? "", agent: $0) }
            return asked.isEmpty ? nil : "Asked \(RoomPeopleLogic.joined(asked))"
        }
        return nil
    }

    /// How long a member's own message counts as a turn that may still run when no agent has answered yet.
    public static let ownTurnWindow: TimeInterval = 15 * 60

    /// Whether a turn this person's own message started may still be running in `thread` (nil: the room's main chat): their
    /// newest message there, sent (not failed), with no agent line after it. The host sends nothing on a member's stream, so
    /// this is the only sign; Stop is scoped to their own turns by the host, so a wrong guess stops nothing.
    public static func ownTurnMayRun(entries: [Entry], thread: String?, now: Date = Date()) -> Bool {
        for e in entries.reversed() where e.threadId == thread {
            // A reply still being written is the turn running; a final one ends it.
            if e.kind == "agent" { return e.data.final != true }
            guard e.isChat else { continue }
            guard e.kind == "user" else { continue }
            // Only the sender's own message carries its nonce in a room (see `ChatRows`).
            guard e.data.clientNonce != nil, e.data.status != "failed", e.data.status != "cancelled" else { return false }
            return now.timeIntervalSince(e.date) < ownTurnWindow
        }
        return false
    }

    /// Room info for a person: one muted line, never a people list.
    public static func ownerLine(room: String, owner: String = ownerLabel) -> String { "\(room) is \(owner)'s room, on \(owner)'s computer. \(capitalized(owner)) sees everything said here." }
}

public extension RoomPeopleLogic {
    /// The invite sheet's room options (Kai's side): only groups that take people, i.e. only Kith agents in them.
    static func inviteRooms(groups: [Bot], find: (String) -> Bot?) -> [(id: String, name: String, agents: [RoomAgent])] {
        groups.filter(\.isGroup).compactMap { g in
            let p = parts(members: g.members, find: find, outsideName: { _ in "Bot" })
            return p.outside.isEmpty && !p.agents.isEmpty ? (g.id, g.name, p.agents) : nil
        }
    }

    /// A new invite from a room's Add: its agents on as guest and the room ticked.
    static func roomInviteStart(agents: [RoomAgent], room: String) -> (roles: [String: InviteRole], rooms: [String]) {
        (Dictionary(uniqueKeysWithValues: agents.map { ($0.id, InviteRole.guest) }), [room])
    }

    /// The warning under an agent switch in the edit sheet, one per room that would close for this person.
    static func closingLines(person: String, closing: [(room: String, name: String, lost: [RoomAgent])]) -> [String] {
        closing.map { c in
            let who = joined(c.lost.map(\.name))
            return "\(PersonName.sentence(person)) is in \(c.name). Without \(who), \(c.name) closes for \(PersonName.mention(person)) and \(who) \(c.lost.count == 1 ? "stops" : "stop") answering there."
        }
    }

    /// The revoke confirm's extra line when the person is in rooms.
    static func revokeLine(person: String, rooms: [String]) -> String? {
        rooms.isEmpty ? nil : "\(joined(rooms)) closes for \(PersonName.mention(person)), and no agent answers there until you remove \(PersonName.mention(person)) from it."
    }
}
