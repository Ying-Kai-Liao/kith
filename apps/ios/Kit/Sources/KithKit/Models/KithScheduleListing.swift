import Foundation

/// The host's `kithSchedules` answer: every agent's routines (Kith schedules), each tagged with its agent and bot id,
/// plus the agents whose routines couldn't be read (bot id → reason).
public struct KithScheduleListing: Decodable, Sendable {
    public var schedules: [KithSchedule]
    public var errors: [String: String]
    public var fetchedAt: Int64?
    /// Every agent's follow-ups that ended today, each with `agent` and `botId`.
    public var followUpsEnded: [KithFollowUp]

    private enum CodingKeys: String, CodingKey { case schedules, errors, fetchedAt, followUpsEnded }
    private struct Skip: Decodable { init(from decoder: Decoder) throws {} }

    public init(schedules: [KithSchedule] = [], errors: [String: String] = [:], fetchedAt: Int64? = nil,
                followUpsEnded: [KithFollowUp] = []) {
        self.followUpsEnded = followUpsEnded
        self.schedules = schedules
        self.errors = errors
        self.fetchedAt = fetchedAt
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        // One bad entry drops out alone.
        var out: [KithSchedule] = []
        if var items = try? c.nestedUnkeyedContainer(forKey: .schedules) {
            while !items.isAtEnd {
                if let item = try? items.decode(KithSchedule.self) { out.append(item) } else { _ = try? items.decode(Skip.self) }
            }
        }
        schedules = out
        var ended: [KithFollowUp] = []
        if var items = try? c.nestedUnkeyedContainer(forKey: .followUpsEnded) {
            while !items.isAtEnd {
                if let item = try? items.decode(KithFollowUp.self) { ended.append(item) } else { _ = try? items.decode(Skip.self) }
            }
        }
        followUpsEnded = ended
        errors = (try? c.decodeIfPresent([String: String].self, forKey: .errors)) ?? [:]
        fetchedAt = (try? c.decodeIfPresent(Int64.self, forKey: .fetchedAt)) ?? nil
    }

    /// A host before `kithSchedules`: the call doesn't exist there.
    public static func isUnknownMethod(_ error: Error) -> Bool {
        guard case let HostError.http(status, message) = error else { return false }
        return status == 404 || message.localizedCaseInsensitiveContains("unknown method")
    }
}

/// Finds the bot behind a host bot id as the schedule listing names it. The listing keys agents by the host's bot id,
/// but a kith agent can be stored under its `hqAgent` name, so a plain `bots[id]` misses it.
public struct KithAgentLookup: Sendable {
    private let agents: [Bot]

    /// Agents only: a room never holds routines.
    public init<S: Sequence>(_ bots: S) where S.Element == Bot {
        agents = bots.filter { !$0.isGroup }
    }

    /// By bot id, then by `hqAgent` equal to the id, then by `hqAgent` equal to the listing's agent name. The two
    /// `hqAgent` matches prefer the owner's own bot (no `welcome`, which only an invited person's chat carries) and a
    /// bot that isn't hidden, so an agent's face doesn't come from a person's copy of it.
    public func bot(id: String, agent: String? = nil) -> Bot? {
        agents.first { $0.id == id }
            ?? preferred { $0.hqAgent == id }
            ?? agent.flatMap { name in preferred { $0.hqAgent == name } }
    }

    private func preferred(_ match: (Bot) -> Bool) -> Bot? {
        let found = agents.filter(match)
        return found.first { $0.welcome == nil && !$0.hidden }
            ?? found.first { $0.welcome == nil }
            ?? found.first { !$0.hidden }
            ?? found.first
    }

    /// A built-in agent (Quick chats' scratch) has no routines; an older host's error for it is not worth showing. A bot the
    /// app doesn't know, or an older bot with no flag, is not built in.
    public func isBuiltin(id: String, agent: String? = nil) -> Bool { bot(id: id, agent: agent)?.builtin == true }
}

/// One agent's section on You > Routines.
public struct KithScheduleGroup: Identifiable, Hashable, Sendable {
    /// The host's bot id.
    public var id: String
    public var title: String
    public var schedules: [KithSchedule]
    /// Why this agent's routines couldn't be read.
    public var error: String?
    /// The kith name the listing gave the agent, for finding its face when the bot id alone doesn't.
    public var agent: String?

    /// One group per agent that has routines or a read error, by name. `names` maps a bot id to its display name; an
    /// id it doesn't know falls back to the listing's agent name.
    public static func group(_ listing: KithScheduleListing, names: [String: String]) -> [KithScheduleGroup] {
        group(listing, name: { id, _ in names[id] }, skip: { _, _ in false })
    }

    /// The same from the computer's bots: a name found by bot id, then by `hqAgent`; built-in agents get no section and
    /// no error line.
    public static func group(_ listing: KithScheduleListing, lookup: KithAgentLookup) -> [KithScheduleGroup] {
        group(listing, name: { id, agent in lookup.bot(id: id, agent: agent)?.name },
              skip: { id, agent in lookup.isBuiltin(id: id, agent: agent) })
    }

    private static func group(_ listing: KithScheduleListing, name: (String, String?) -> String?,
                              skip: (String, String?) -> Bool) -> [KithScheduleGroup] {
        var byBot: [String: [KithSchedule]] = [:]
        var agents: [String: String] = [:]
        // A follow-up lives under Follow-ups, not again in its agent's routines.
        for job in listing.schedules where job.followUp == nil {
            guard let bot = job.botId else { continue }
            byBot[bot, default: []].append(job)
            if let agent = job.agent { agents[bot] = agent }
        }
        let bots = Set(byBot.keys).union(listing.errors.keys).filter { !skip($0, agents[$0]) }
        return bots.map { bot in
            let jobs = (byBot[bot] ?? []).sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
            return KithScheduleGroup(id: bot, title: name(bot, agents[bot]) ?? agents[bot] ?? bot, schedules: jobs,
                                     error: listing.errors[bot], agent: agents[bot])
        }
        .sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
    }
}
