import Foundation

/// A project a topic belongs to.
public struct WorkProject: Decodable, Sendable, Hashable {
    public var id: String
    public var name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

/// One topic of Work (the host's `workItems`, owner only): a thread, PR or schedule Kai wrote in.
public struct WorkTopic: Decodable, Sendable, Hashable, Identifiable {
    public enum Kind: String, Sendable, Hashable {
        case thread, pr, schedule, small
    }

    /// Where the topic's open question lives, so a tap can land on it.
    public struct Ask: Decodable, Sendable, Hashable {
        public var text: String
        public var entryId: String
        public var chat: String
        public var thread: String?

        public init(text: String = "", entryId: String, chat: String, thread: String? = nil) {
            self.text = text
            self.entryId = entryId
            self.chat = chat
            self.thread = thread
        }

        private enum CodingKeys: String, CodingKey { case text, entryId, chat, thread }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            text = (try? c.decodeIfPresent(String.self, forKey: .text)) ?? ""
            entryId = try c.decode(String.self, forKey: .entryId)
            chat = try c.decode(String.self, forKey: .chat)
            thread = try? c.decodeIfPresent(String.self, forKey: .thread)
        }
    }

    /// A step of a PR topic ("merged" when it landed).
    public struct Stop: Decodable, Sendable, Hashable {
        public var n: Int
        public var title: String?
        public var state: String?

        public init(n: Int, title: String? = nil, state: String? = nil) {
            self.n = n
            self.title = title
            self.state = state
        }
    }

    public var id: String
    public var kind: Kind
    public var title: String
    public var project: WorkProject?
    /// Bot ids, last speaker last.
    public var agents: [String]
    public var ask: Ask?
    /// An ask older than the host's window: not shown, and the topic is not Your turn.
    public var staleAsk: String?
    public var kaiCount: Int
    public var msgCount: Int
    public var threadCount: Int
    public var stops: [Stop]
    public var updatedAt: Int64
    /// The first sentence of the newest agent message, for the row's one line; empty from an older host.
    public var lastLine: String

    public var isYourTurn: Bool { ask != nil }
    public var merged: Int { stops.filter { $0.state == "merged" }.count }

    public init(id: String, kind: Kind = .thread, title: String, project: WorkProject? = nil, agents: [String] = [],
                ask: Ask? = nil, staleAsk: String? = nil, kaiCount: Int = 0, msgCount: Int = 0, threadCount: Int = 1,
                stops: [Stop] = [], updatedAt: Int64 = 0, lastLine: String = "") {
        self.id = id
        self.kind = kind
        self.title = title
        self.project = project
        self.agents = agents
        self.ask = ask
        self.staleAsk = staleAsk
        self.kaiCount = kaiCount
        self.msgCount = msgCount
        self.threadCount = threadCount
        self.stops = stops
        self.updatedAt = updatedAt
        self.lastLine = lastLine
    }

    private enum CodingKeys: String, CodingKey {
        case id, kind, title, project, agents, ask, staleAsk, kaiCount, msgCount, threadCount, stops, updatedAt, lastLine
    }

    /// Tolerant: a missing optional is nil or zero, an unknown kind is a thread.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = ((try? c.decodeIfPresent(String.self, forKey: .kind)) ?? nil).flatMap { Kind(rawValue: $0) } ?? .thread
        title = (try? c.decodeIfPresent(String.self, forKey: .title)) ?? ""
        project = try? c.decodeIfPresent(WorkProject.self, forKey: .project)
        agents = (try? c.decodeIfPresent([String].self, forKey: .agents)) ?? []
        ask = try? c.decodeIfPresent(Ask.self, forKey: .ask)
        staleAsk = try? c.decodeIfPresent(String.self, forKey: .staleAsk)
        kaiCount = (try? c.decodeIfPresent(Int.self, forKey: .kaiCount)) ?? 0
        msgCount = (try? c.decodeIfPresent(Int.self, forKey: .msgCount)) ?? 0
        threadCount = (try? c.decodeIfPresent(Int.self, forKey: .threadCount)) ?? 1
        stops = (try? c.decodeIfPresent([Stop].self, forKey: .stops)) ?? []
        updatedAt = (try? c.decodeIfPresent(Int64.self, forKey: .updatedAt)) ?? 0
        lastLine = (try? c.decodeIfPresent(String.self, forKey: .lastLine)) ?? ""
    }
}

/// What the host did not list: small chats. `agentRunsWithoutYou` is always 0 now (agent-only topics are listed); it
/// stays decodable for older hosts, and no screen shows it.
public struct WorkCounts: Decodable, Sendable, Hashable {
    public var agentRunsWithoutYou: Int
    public var smallChats: Int

    public init(agentRunsWithoutYou: Int = 0, smallChats: Int = 0) {
        self.agentRunsWithoutYou = agentRunsWithoutYou
        self.smallChats = smallChats
    }

    private enum CodingKeys: String, CodingKey { case agentRunsWithoutYou, smallChats }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        agentRunsWithoutYou = (try? c.decodeIfPresent(Int.self, forKey: .agentRunsWithoutYou)) ?? 0
        smallChats = (try? c.decodeIfPresent(Int.self, forKey: .smallChats)) ?? 0
    }
}

/// What Work draws for a bound project under its name: the kind's word and the glance blocks (none yet is fine).
public struct ProjectGlance: Sendable, Hashable {
    public static let defaultKind = "kith/topics"
    public var kind: HostContract.PageKind
    public var blocks: [Blocks.Block]

    public init(kind: HostContract.PageKind, blocks: [Blocks.Block] = []) {
        self.kind = kind
        self.blocks = blocks
    }
}

/// `workItems`' answer: a section per project (`project` nil for none), the counts left out, and the host rev.
public struct WorkAnswer: Decodable, Sendable {
    public struct Section: Decodable, Sendable {
        public var project: WorkProject?
        public var topics: [WorkTopic]
        /// A project bound to a page kind: its kind and the few blocks Work draws under the name. An old host sends neither.
        public var kind: HostContract.PageKind?
        public var glance: [Blocks.Block]?

        public init(project: WorkProject? = nil, topics: [WorkTopic] = [], kind: HostContract.PageKind? = nil, glance: [Blocks.Block]? = nil) {
            self.project = project
            self.topics = topics
            self.kind = kind
            self.glance = glance
        }

        private enum CodingKeys: String, CodingKey { case project, topics, kind, glance }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            project = try? c.decodeIfPresent(WorkProject.self, forKey: .project)
            // One bad topic costs only itself.
            let raw = (try? c.decodeIfPresent([Lossy<WorkTopic>].self, forKey: .topics)) ?? []
            topics = raw.compactMap(\.value)
            kind = try? c.decodeIfPresent(HostContract.PageKind.self, forKey: .kind)
            glance = try? c.decodeIfPresent([Blocks.Block].self, forKey: .glance)
        }
    }

    public var sections: [Section]
    public var counts: WorkCounts
    public var rev: Int64

    public init(sections: [Section] = [], counts: WorkCounts = WorkCounts(), rev: Int64 = 0) {
        self.sections = sections
        self.counts = counts
        self.rev = rev
    }

    private enum CodingKeys: String, CodingKey { case sections, counts, rev }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let raw = (try? c.decodeIfPresent([Lossy<Section>].self, forKey: .sections)) ?? []
        sections = raw.compactMap(\.value)
        counts = (try? c.decodeIfPresent(WorkCounts.self, forKey: .counts)) ?? WorkCounts()
        rev = (try? c.decodeIfPresent(Int64.self, forKey: .rev)) ?? 0
    }

    /// Each bound project's kind and glance, by project id. The default kind is not a binding.
    var glances: [String: ProjectGlance] {
        var out: [String: ProjectGlance] = [:]
        let limit = Blocks.places[.glance]?.maxBlocks ?? 4
        for section in sections {
            guard let id = section.project?.id, let kind = section.kind, kind.id != ProjectGlance.defaultKind else { continue }
            out[id] = ProjectGlance(kind: kind, blocks: Array((section.glance ?? []).prefix(limit)))
        }
        return out
    }

    /// Every topic, each with its section's project when it names none.
    var topics: [WorkTopic] {
        sections.flatMap { section in
            section.topics.map { t in
                var t = t
                if t.project == nil { t.project = section.project }
                return t
            }
        }
    }
}

private struct Lossy<T: Decodable>: Decodable {
    let value: T?
    init(from decoder: Decoder) throws { value = try? T(from: decoder) }
}
