import Foundation

// Making a group with people in it (designer SPEC "People in a new group"; the same rules as the desktop's
// shared/new-group.ts): what each row says, who gets which agent, the request id, and the card for who isn't in yet. Pure.

/// One id per new group: kept over every try of the same Create, so a lost answer makes no second group; other agents or
/// another name are another group.
public struct GroupRequest: Hashable, Sendable {
    public var id: String
    var members: [String]
    var name: String

    public static func next(_ before: GroupRequest?, members: [String], name: String, newId: () -> String = { UUID().uuidString }) -> GroupRequest {
        let members = members.sorted()
        if let before, before.members == members, before.name == name { return before }
        return GroupRequest(id: newId(), members: members, name: name)
    }
}

/// A person picked for the group, and what the row said the person gets.
public struct Joining: Hashable, Sendable, Identifiable {
    /// Giving comes first: someone it failed for is not added.
    public enum Step: Hashable, Sendable { case give, add, joined }
    public var personId: String
    public var name: String
    public var gives: [RoomAgent]
    public var role: InviteRole
    public var step: Step
    /// Why the step failed, nil while it has not.
    public var failed: String?
    public var id: String { personId }
}

/// Who isn't in the group yet, and why: one card for all.
public struct NotInCard: Hashable, Sendable {
    public var title: String
    public var lines: [String]
}

public enum NewGroupLogic {
    /// "Ines" for "Ines Duarte" inside a sentence.
    private static func called(_ name: String) -> String { PersonName.first(PersonName.mention(name)) }
    private static func capital(_ s: String) -> String { s.prefix(1).uppercased() + s.dropFirst() }
    private static func names(_ agents: [RoomAgent]) -> String { RoomPeopleLogic.joined(agents.map(\.name)) }

    /// The suggested name: agents only, since everyone in the group reads it. One agent is never just its name, which is its own chat.
    public static func suggestedName(_ agents: [String]) -> String { agents.count == 1 ? "\(agents[0]) group" : agents.joined(separator: ", ") }

    /// The people a new group can take, the ones seen last first.
    public static func pickable(_ people: [HostPerson]) -> [HostPerson] {
        func seen(_ p: HostPerson) -> Int64 { p.devices.map { $0.connected == true ? .max : $0.lastSeenAt ?? 0 }.max() ?? 0 }
        return people.filter { !$0.revoked }.enumerated()
            .sorted { (seen($0.element), -$0.offset) > (seen($1.element), -$1.offset) }.map(\.element)
    }

    /// Under a picked person: what Create gives. Nil when nothing is missing.
    public static func getsLine(_ missing: [RoomAgent]) -> String? { missing.isEmpty ? nil : "Gets \(names(missing))" }
    /// Under a person not picked yet.
    public static func lacksLine(_ missing: [RoomAgent]) -> String? { missing.isEmpty ? nil : "Doesn't have \(names(missing))" }

    /// The caption under People. `picked` are the people chosen by name, `link` whether a new person is.
    public static func peopleNote(picked: [HostPerson], agents: [RoomAgent], link: Bool) -> String? {
        let getting = picked.map { ($0, RoomPeopleLogic.missing($0, agents: agents)) }.filter { !$0.1.isEmpty }
        var said: [String] = []
        if getting.count == 1 { said.append("\(capital(called(getting[0].0.name))) can then use \(names(getting[0].1)) in a 1:1 too.") }
        if getting.count > 1 { said.append("They can then use the agents they get in a 1:1 too.") } // pronoun-ok: several people
        if !picked.isEmpty { said.append("People see only what's said after joining. Every card comes to you.") }
        if link { said.append("You get a link to send once the group is made. It works once, for 7 days.") }
        return said.isEmpty ? nil : said.joined(separator: " ")
    }

    public static func outsideBotNote(_ bot: String) -> String { "People can't join a group with an outside bot. Remove \(bot) to add people." }

    /// What picking these people means once the group is made.
    public static func joining(_ picked: [HostPerson], agents: [RoomAgent], roles: [String: InviteRole]) -> [Joining] {
        picked.map { p in
            let gives = RoomPeopleLogic.missing(p, agents: agents)
            return Joining(personId: p.personId, name: p.name, gives: gives, role: roles[p.personId] ?? .guest, step: gives.isEmpty ? .add : .give)
        }
    }

    /// The roles to save to give someone what the row named: added to what `person` (read again just before) has now, and
    /// never lowering it. Nil when nothing is missing by now.
    public static func rolesToGive(_ person: HostPerson, _ j: Joining) -> [String: InviteRole]? {
        let missing = RoomPeopleLogic.missing(person, agents: j.gives)
        if missing.isEmpty { return nil }
        return RoomPeopleLogic.grantRoles(person, given: Dictionary(uniqueKeysWithValues: missing.map { ($0.id, j.role) }))
    }

    /// The card above the box. Nil when everybody is in.
    public static func notInCard(_ all: [Joining], linkFailed: String?) -> NotInCard? {
        let out = all.filter { $0.failed != nil }
        let link = "Couldn't make the invite link"
        if out.isEmpty { return linkFailed.map { NotInCard(title: link, lines: [$0]) } }
        var lines: [String] = []
        for j in out {
            let line = j.step == .give ? "Couldn't give \(called(j.name)) \(names(j.gives)). \(j.failed ?? "")"
                : j.gives.isEmpty ? j.failed ?? "" : "\(capital(called(j.name))) can use \(names(j.gives)) now, but couldn't join."
            if !lines.contains(line) { lines.append(line) }
        }
        if let linkFailed { lines.append("\(link). \(linkFailed)") }
        return NotInCard(title: "\(capital(RoomPeopleLogic.joined(out.map { called($0.name) }))) \(out.count == 1 ? "isn't" : "aren't") in the group yet", lines: lines)
    }

    /// Under the link: what opening it does.
    public static func linkJoins(group: String, agents: [RoomAgent]) -> String { "Whoever opens it joins \(group) and gets \(names(agents))." }
}
