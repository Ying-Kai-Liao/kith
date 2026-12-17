import Foundation

/// A follow-up: a one-time job an agent set for itself. Job rows of `kithInfo` and `kithSchedules` carry one as `followUp`
/// while it is coming; one that ended today comes in `followUpsEnded` until local midnight (`serve/docs/bot-info.md`).
/// Every field but the id is optional on the wire, so an older or newer host still decodes.
public struct KithFollowUp: Decodable, Hashable, Sendable, Identifiable {
    public enum State: String, Sendable { case coming, fired, expired, cancelled }

    public struct Source: Decodable, Hashable, Sendable {
        public var chat: String
        public var thread: String?
        public var entry: String?

        public init(chat: String, thread: String? = nil, entry: String? = nil) {
            self.chat = chat
            self.thread = thread
            self.entry = entry
        }
    }

    public struct Reply: Decodable, Hashable, Sendable {
        public var chat: String
        public var entry: String

        public init(chat: String, entry: String) {
            self.chat = chat
            self.entry = entry
        }
    }

    /// From the notify package: whether the post makes a sound, waits out quiet hours, or went silent over the cap.
    public struct Notify: Decodable, Hashable, Sendable {
        public enum Kind: String, Sendable { case sent, silent, held }
        public var kind: Kind
        public var until: Date?
        public var countToday: Int?

        private enum CodingKeys: String, CodingKey { case kind, until, countToday }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            guard let kind = (try? c.decode(String.self, forKey: .kind)).flatMap(Kind.init(rawValue:)) else {
                throw DecodingError.dataCorruptedError(forKey: .kind, in: c, debugDescription: "unknown notify kind")
            }
            self.kind = kind
            until = (try? c.decode(KithDate.self, forKey: .until))?.date
            countToday = try? c.decode(Int.self, forKey: .countToday)
        }

        public init(kind: Kind, until: Date? = nil, countToday: Int? = nil) {
            self.kind = kind
            self.until = until
            self.countToday = countToday
        }
    }

    public var id: String
    /// The job to remove to cancel it.
    public var jobId: String
    public var state: State
    /// `owner_app`, `terminal`, `routine` or `agent`.
    public var setBy: String
    /// What will happen, in the agent's words.
    public var reason: String
    /// When it is set to fire.
    public var at: Date
    public var source: Source?
    public var ownerRequested: Bool
    public var urgent: Bool
    public var topic: String?
    public var expiresAt: Date?
    /// The message that made it, cut short: the promise, or what the person asked.
    public var quote: String?
    public var endedAt: Date?
    /// A plain sentence: "cancelled by Kai", "missed: its time passed".
    public var endedWhy: String?
    public var reply: Reply?
    public var notify: Notify?
    /// Only in `kithSchedules`' `followUpsEnded`: the agent's kith name and the host's bot id.
    public var agent: String?
    public var botId: String?

    private enum CodingKeys: String, CodingKey {
        case id, jobId, state, setBy, reason, at, source, ownerRequested, urgent, topic, expiresAt, quote
        case endedAt, endedWhy, reply, notify, agent, botId
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        jobId = (try? c.decode(String.self, forKey: .jobId)) ?? id
        state = (try? c.decode(String.self, forKey: .state)).flatMap(State.init(rawValue:)) ?? .coming
        setBy = (try? c.decode(String.self, forKey: .setBy)) ?? "agent"
        reason = (try? c.decode(String.self, forKey: .reason)) ?? ""
        at = (try? c.decode(KithDate.self, forKey: .at))?.date ?? .distantFuture
        source = try? c.decode(Source.self, forKey: .source)
        ownerRequested = (try? c.decode(Bool.self, forKey: .ownerRequested)) ?? false
        urgent = (try? c.decode(Bool.self, forKey: .urgent)) ?? false
        topic = try? c.decode(String.self, forKey: .topic)
        expiresAt = (try? c.decode(KithDate.self, forKey: .expiresAt))?.date
        quote = try? c.decode(String.self, forKey: .quote)
        endedAt = (try? c.decode(KithDate.self, forKey: .endedAt))?.date
        endedWhy = try? c.decode(String.self, forKey: .endedWhy)
        reply = try? c.decode(Reply.self, forKey: .reply)
        notify = try? c.decode(Notify.self, forKey: .notify)
        agent = try? c.decode(String.self, forKey: .agent)
        botId = try? c.decode(String.self, forKey: .botId)
    }

    public init(id: String, jobId: String? = nil, state: State = .coming, setBy: String = "agent", reason: String, at: Date,
                source: Source? = nil, ownerRequested: Bool = false, urgent: Bool = false, topic: String? = nil,
                expiresAt: Date? = nil, quote: String? = nil, endedAt: Date? = nil, endedWhy: String? = nil,
                reply: Reply? = nil, notify: Notify? = nil, agent: String? = nil, botId: String? = nil) {
        self.id = id
        self.jobId = jobId ?? id
        self.state = state
        self.setBy = setBy
        self.reason = reason
        self.at = at
        self.source = source
        self.ownerRequested = ownerRequested
        self.urgent = urgent
        self.topic = topic
        self.expiresAt = expiresAt
        self.quote = quote
        self.endedAt = endedAt
        self.endedWhy = endedWhy
        self.reply = reply
        self.notify = notify
        self.agent = agent
        self.botId = botId
    }

    public var isEnded: Bool { state != .coming }
}

/// The Follow-ups section's rows: what is coming by fire time, then what ended today, latest first.
public struct KithFollowUps: Hashable, Sendable {
    public var coming: [KithFollowUp]
    public var earlier: [KithFollowUp]

    public var isEmpty: Bool { coming.isEmpty && earlier.isEmpty }

    /// `coming` from job rows' `followUp`, `ended` from `followUpsEnded`. `botId` keeps one agent's rows; a row with no
    /// bot id of its own (an agent page's data is already one agent's) always passes.
    public static func group(jobs: [KithSchedule], ended: [KithFollowUp], botId: String? = nil) -> KithFollowUps {
        let live = jobs.filter { botId == nil || $0.botId == nil || $0.botId == botId }
            .compactMap { job -> KithFollowUp? in
                guard var fu = job.followUp, fu.state == .coming else { return nil }
                if fu.botId == nil { fu.botId = job.botId }
                if fu.agent == nil { fu.agent = job.agent }
                return fu
            }
        let done = ended.filter { $0.isEnded && (botId == nil || $0.botId == nil || $0.botId == botId) }
        return KithFollowUps(
            coming: live.sorted { $0.at < $1.at },
            earlier: done.sorted { ($0.endedAt ?? $0.at) > ($1.endedAt ?? $1.at) })
    }

    /// The jobs a normal routines list shows: a job that is a follow-up lives in Follow-ups and not again there.
    public static func plain(_ jobs: [KithSchedule]) -> [KithSchedule] { jobs.filter { $0.followUp == nil } }
}
