import Foundation

// An invited person's side of a group with the owner's agents (designer prototype pp_pages.py `jasmine()`: S['jv:demo'],
// K['jvadd'], K['jvag:*']). Which agents are hers and which are the owner's, the notes the room's waiting pointers become, her
// own questions, the box's default @tag and the + sheet's rows. Pure: the views draw it, the tests hold the rules.

/// What the host puts in a room pointer for the person it waits on (`room_pointer::person_copy`): the question and its answers.
public struct RoomAsk: Codable, Hashable, Sendable {
    public var title: String?
    public var options: [PermissionOption]?
}

/// One of a room's agents, as the invited person sees it: hers (given to her, with the level) or the owner's.
public struct GroupAgent: Hashable, Identifiable, Sendable {
    /// The member bot's id (a reply's author is this).
    public var id: String
    public var name: String
    /// The agent's name in her grants (what `addRoomAgent` takes); nil for the owner's own agent.
    public var agent: String?
    public var role: InviteRole?
    public var isMine: Bool { role != nil }
}

/// A waiting pointer drawn as a quiet note: the line, and the bold "waiting on Kai" after the dot (nil once it closed).
public struct GroupNote: Hashable, Sendable {
    public enum Kind: Hashable, Sendable { case ownerAsk, hold, someoneElse, answered, invite }
    public var kind: Kind
    public var lead: String
    public var waiting: String?
}

/// One row of the + sheet's agent groups.
public struct GroupAddRow: Hashable, Identifiable, Sendable {
    public enum Trailing: Hashable, Sendable {
        /// The owner's agent: no button.
        case nothing
        case inGroup
        /// She added it here: it can be taken back.
        case remove
        case add
        /// The call is in flight: the button is off.
        case working
    }

    public var id: String
    public var name: String
    public var line: String
    public var trailing: Trailing
}

public enum MemberGroupLogic {
    public static let pointerNotice = "roomCardWaiting"

    // MARK: who is whose

    /// The room's agents, each marked with her grant when she has one. A host before `agentList` names only the agents, so
    /// the name stands for the id.
    public static func agents(room: HostContract.MyRoom?, granted: [GrantedAgent]?) -> [GroupAgent] {
        guard let room else { return [] }
        let listed = room.agentList?.map { ($0.id, $0.name) } ?? room.agents.map { ($0, $0) }
        return listed.map { id, name in
            let grant = granted?.first { $0.agent == id || same($0.agent, name) || same($0.title, name) }
            return GroupAgent(id: id, name: name, agent: grant?.agent, role: grant?.role)
        }
    }

    private static func same(_ a: String, _ b: String) -> Bool { a.caseInsensitiveCompare(b) == .orderedSame }

    /// The agent a pointer or reply names, in the room's list.
    public static func agent(named name: String?, in agents: [GroupAgent]) -> GroupAgent? {
        guard let name else { return nil }
        return agents.first { $0.id == name || same($0.name, name) }
    }

    // MARK: header and top note

    /// "Kai, you, coder, video": the owner, her, then the room's agents.
    public static func subtitle(owner: String, agents: [GroupAgent]) -> String {
        ([owner, "you"] + agents.map(\.name)).joined(separator: ", ")
    }

    /// "Kai started this from your chat · coder is Kai's, video is shared with you". Only what the data says: the part about
    /// the chat needs `startedFromChat` (no host field says it yet), the rest the room's agents and her grants.
    public static func topNote(owner: String, agents: [GroupAgent], startedFromChat: Bool) -> String? {
        let theirs = agents.filter { !$0.isMine }.map(\.name)
        let hers = agents.filter(\.isMine).map(\.name)
        var clauses: [String] = []
        if !theirs.isEmpty { clauses.append("\(RoomPeopleLogic.joined(theirs)) \(theirs.count == 1 ? "is" : "are") \(InviteeCrew.possessive(owner))") }
        if !hers.isEmpty { clauses.append("\(RoomPeopleLogic.joined(hers)) \(hers.count == 1 ? "is" : "are") shared with you") }
        guard !clauses.isEmpty else { return nil }
        let body = clauses.joined(separator: ", ")
        return startedFromChat ? "\(owner) started this from your chat · \(body)" : body
    }

    // MARK: the waiting pointers

    public static func isPointer(_ entry: Entry) -> Bool {
        entry.kind == "notice" && entry.data.notice == pointerNotice
    }

    /// The agent that spoke last in the room: what the box's @tag is until she picks another (designer 12-01).
    public static func defaultTag(entries: [Entry], agents: [GroupAgent]) -> GroupAgent? {
        for e in entries.sorted(by: { $0.seq > $1.seq }) where e.kind == "agent" && e.data.unanswered != true {
            if let hit = agents.first(where: { $0.id == e.data.author }) { return hit }
        }
        return nil
    }

    /// The text as sent: it goes to the tagged agent unless it already @'s one of the room's agents.
    public static func tagged(_ text: String, tag: GroupAgent?, agents: [GroupAgent]) -> String {
        guard let tag, !agents.contains(where: { MemberRoomLogic.mentions(text, agent: $0.name) }) else { return text }
        return "@\(tag.name) \(text)"
    }

    /// Her own newest message before the pointer, the one her @ of the agent would come from.
    private static func herMessage(before pointer: Entry, in entries: [Entry]) -> Entry? {
        // The host gives the sender's own `clientNonce` to the sender alone, so it marks hers among everyone's lines.
        entries.filter { $0.kind == "user" && $0.data.clientNonce != nil && $0.seq < pointer.seq && $0.data.status != "cancelled" }
            .max { $0.seq < $1.seq }
    }

    /// The note a pointer is drawn as, nil for one that is hers to answer (that is a question, `ask(from:)`).
    ///
    /// The host tells her who the card waits on, not what it is: a hold (her @ of an agent she wasn't given) and the owner's
    /// own ask look the same. A hold is an agent that is not hers AND was @'d in her newest message before the pointer.
    public static func note(for pointer: Entry, entries: [Entry], agents: [GroupAgent], owner: String) -> GroupNote? {
        guard isPointer(pointer) else { return nil }
        // A proposal to let someone in reads on its own (`RoomInviteLogic.note`, which knows which are hers).
        if pointer.data.kind == RoomInviteLogic.toolKind { return nil }
        let name = pointer.data.agent ?? "An agent"
        let who = clean(pointer.data.ownerName) ?? owner
        let on = pointer.data.waitingOn ?? "owner"
        if pointer.data.state == "closed" { return GroupNote(kind: .answered, lead: "\(name) · \(who) answered", waiting: nil) }
        if on != "owner" {
            if pointer.data.card != nil { return nil }
            return GroupNote(kind: .someoneElse, lead: "\(name) asked someone in the room", waiting: "waiting on them")
        }
        let held = agent(named: name, in: agents).map { !$0.isMine } ?? true
        if held, let mine = herMessage(before: pointer, in: entries), MemberRoomLogic.mentions(mine.data.text ?? "", agent: name) {
            return GroupNote(kind: .hold, lead: "\(name) isn't shared with you, so \(who) is asked once before it answers you here", waiting: "waiting on \(who)")
        }
        return GroupNote(kind: .ownerAsk, lead: "\(name) asked \(who)", waiting: "waiting on \(who)")
    }

    private static func clean(_ s: String?) -> String? {
        let t = s?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return t.isEmpty ? nil : t
    }

    /// Her question as a permission-shaped entry, so the Feed's question parser (`FeedAskCards.question`) reads it: the card it
    /// answers, the agent's own answers. Nil unless the pointer is open, waits on her (the host sent her its card) and has at
    /// least two answers.
    public static func ask(from pointer: Entry) -> Entry? {
        guard isPointer(pointer), pointer.data.state != "closed", pointer.data.waitingOn.map({ $0 != "owner" }) == true,
              let card = pointer.data.card, let options = pointer.data.ask?.options, options.count >= 2 else { return nil }
        var data = EntryData(status: "pending")
        data.toolName = "AskUserQuestion"
        data.toolKind = "other"
        data.title = pointer.data.ask?.title
        data.options = options
        data.agent = pointer.data.agent
        data.canAnswer = true
        return Entry(id: card, seq: pointer.seq, botId: pointer.botId, rev: pointer.rev, kind: "permission", turn: pointer.turn, data: data,
                     createdAt: pointer.createdAt, updatedAt: pointer.updatedAt)
    }

    /// The host refused her answer because the card is not open any more (Kai or the clock answered first).
    public static func isAnsweredRefusal(_ error: Error) -> Bool {
        if MemberRoomLogic.isClosedRefusal(error) { return true }
        let text = "\(error)".lowercased() + error.localizedDescription.lowercased()
        return text.contains("once_only") || text.contains("already answered")
    }

    // MARK: the + sheet

    /// "$20 a month": the one limit her agents here share, nil when it is unknown or the agents differ.
    public static func limitLine(_ usage: [HostContract.MyUsageAgent], agents: [GroupAgent]) -> String? {
        let mine = Set(agents.compactMap(\.agent))
        let rows = usage.filter { mine.contains($0.agent) }
        guard !rows.isEmpty, rows.allSatisfy({ $0.limitCents != nil && $0.limitUnknown != true }) else { return nil }
        let limits = Set(rows.compactMap(\.limitCents))
        guard limits.count == 1, let cents = limits.first else { return nil }
        let dollars = Double(cents) / 100
        return (dollars == dollars.rounded() ? "$\(Int(dollars))" : String(format: "$%.2f", dollars)) + " a month"
    }

    /// "Agents shared with you": each agent she was given, in her grant order, with its level and where it stands here.
    public static func sharedRows(granted: [GrantedAgent], agents: [GroupAgent], added: Set<String>, working: Set<String>) -> [GroupAddRow] {
        granted.map { grant in
            let inRoom = agents.contains { $0.agent == grant.agent }
            let trailing: GroupAddRow.Trailing = working.contains(grant.agent) ? .working : !inRoom ? .add : added.contains(grant.agent) ? .remove : .inGroup
            return GroupAddRow(id: grant.agent, name: grant.title, line: grant.role == .member ? "Can work" : "Can ask", trailing: trailing)
        }
    }

    /// The owner's agents in the group that aren't hers: no button.
    public static func ownerRows(owner: String, agents: [GroupAgent]) -> [GroupAddRow] {
        agents.filter { !$0.isMine }.map {
            GroupAddRow(id: $0.id, name: $0.name, line: "\(InviteeCrew.possessive(owner)) · in this group, asks \(owner) before answering you", trailing: .nothing)
        }
    }

    public static func addFooter(owner: String) -> String {
        "Only agents \(owner) shared with you. To bring in another of \(InviteeCrew.possessive(owner)) agents, ask \(owner) in the chat."
    }
}
