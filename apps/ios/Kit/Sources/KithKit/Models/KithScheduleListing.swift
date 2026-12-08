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

/// One agent's section on You > Routines.
public struct KithScheduleGroup: Identifiable, Hashable, Sendable {
    /// The host's bot id.
    public var id: String
    public var title: String
    public var schedules: [KithSchedule]
    /// Why this agent's routines couldn't be read.
    public var error: String?

    /// One group per agent that has routines or a read error, by name. `names` maps a bot id to its display name; an
    /// id it doesn't know falls back to the listing's agent name.
    public static func group(_ listing: KithScheduleListing, names: [String: String]) -> [KithScheduleGroup] {
        var byBot: [String: [KithSchedule]] = [:]
        var agents: [String: String] = [:]
        // A follow-up lives under Follow-ups, not again in its agent's routines.
        for job in listing.schedules where job.followUp == nil {
            guard let bot = job.botId else { continue }
            byBot[bot, default: []].append(job)
            if let agent = job.agent { agents[bot] = agent }
        }
        let bots = Set(byBot.keys).union(listing.errors.keys)
        return bots.map { bot in
            let jobs = (byBot[bot] ?? []).sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
            return KithScheduleGroup(id: bot, title: names[bot] ?? agents[bot] ?? bot, schedules: jobs, error: listing.errors[bot])
        }
        .sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
    }
}
