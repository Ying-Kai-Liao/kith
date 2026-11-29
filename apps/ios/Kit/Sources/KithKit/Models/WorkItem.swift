import Foundation

/// What a piece of work is doing now. The host orders them yourTurn > moving > waiting > quiet; an item is only done or
/// dropped when it was stored so (idle is never done). A state this app does not know reads as quiet.
public enum WorkState: String, Sendable, Hashable {
    case yourTurn, moving, waiting, quiet, done, dropped

    /// Home lists only these three.
    public var isOnHome: Bool { self == .yourTurn || self == .moving || self == .waiting }
    public var isFinished: Bool { self == .done || self == .dropped }
}

/// One item of Work (the host's `workItems`, owner only): a topic of a project that agents move along.
public struct WorkItem: Decodable, Sendable, Hashable, Identifiable {
    public struct Project: Decodable, Sendable, Hashable {
        public var id: String
        public var name: String

        public init(id: String, name: String) {
            self.id = id
            self.name = name
        }
    }

    /// Where the item's open question lives, so a tap can land on it.
    public struct Ask: Decodable, Sendable, Hashable {
        public var entryId: String
        public var chat: String
        public var thread: String?

        public init(entryId: String, chat: String, thread: String? = nil) {
            self.entryId = entryId
            self.chat = chat
            self.thread = thread
        }
    }

    public var id: String
    public var title: String
    public var project: Project?
    /// Bot ids, last speaker last.
    public var agents: [String]
    public var thumb: String?
    public var state: WorkState
    /// yourTurn: the ask's question; moving: what the agent is doing; waiting: who; done: the last sentence.
    public var line: String
    public var ask: Ask?
    public var waitingOn: String?
    public var doneWord: String?
    public var updatedAt: Int64
    public var doneAt: Int64?

    public init(id: String, title: String, project: Project? = nil, agents: [String] = [], thumb: String? = nil,
                state: WorkState = .quiet, line: String = "", ask: Ask? = nil, waitingOn: String? = nil,
                doneWord: String? = nil, updatedAt: Int64 = 0, doneAt: Int64? = nil) {
        self.id = id
        self.title = title
        self.project = project
        self.agents = agents
        self.thumb = thumb
        self.state = state
        self.line = line
        self.ask = ask
        self.waitingOn = waitingOn
        self.doneWord = doneWord
        self.updatedAt = updatedAt
        self.doneAt = doneAt
    }

    private enum CodingKeys: String, CodingKey {
        case id, title, project, agents, thumb, status, state, line, ask, waitingOn, doneWord, updatedAt, doneAt
    }

    /// Tolerant: a missing optional is nil, an unknown state is quiet; `status` finishes an item the state missed.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        project = try? c.decodeIfPresent(Project.self, forKey: .project)
        agents = (try? c.decodeIfPresent([String].self, forKey: .agents)) ?? []
        thumb = try? c.decodeIfPresent(String.self, forKey: .thumb)
        let raw = try? c.decodeIfPresent(String.self, forKey: .state)
        var parsed = raw.flatMap { WorkState(rawValue: $0) } ?? .quiet
        if !parsed.isFinished, let status = try? c.decodeIfPresent(String.self, forKey: .status) {
            if status == "done" { parsed = .done } else if status == "dropped" { parsed = .dropped }
        }
        state = parsed
        line = try c.decodeIfPresent(String.self, forKey: .line) ?? ""
        ask = try? c.decodeIfPresent(Ask.self, forKey: .ask)
        waitingOn = try? c.decodeIfPresent(String.self, forKey: .waitingOn)
        doneWord = try? c.decodeIfPresent(String.self, forKey: .doneWord)
        updatedAt = (try? c.decodeIfPresent(Int64.self, forKey: .updatedAt)) ?? 0
        doneAt = try? c.decodeIfPresent(Int64.self, forKey: .doneAt)
    }
}

/// `workItems`' answer: the items, how many were finished this week and how many are older than the list, per project
/// id ("" for no project), and the host rev it was read at.
public struct WorkAnswer: Decodable, Sendable {
    public var items: [WorkItem]
    public var doneThisWeek: [String: Int]
    public var earlier: [String: Int]
    public var rev: Int64

    public init(items: [WorkItem] = [], doneThisWeek: [String: Int] = [:], earlier: [String: Int] = [:], rev: Int64 = 0) {
        self.items = items
        self.doneThisWeek = doneThisWeek
        self.earlier = earlier
        self.rev = rev
    }

    private enum CodingKeys: String, CodingKey { case items, doneThisWeek, earlier, rev }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        // One bad item costs only itself.
        let raw = (try? c.decodeIfPresent([Lossy<WorkItem>].self, forKey: .items)) ?? []
        items = raw.compactMap(\.value)
        doneThisWeek = (try? c.decodeIfPresent([String: Int].self, forKey: .doneThisWeek)) ?? [:]
        earlier = (try? c.decodeIfPresent([String: Int].self, forKey: .earlier)) ?? [:]
        rev = (try? c.decodeIfPresent(Int64.self, forKey: .rev)) ?? 0
    }

    private struct Lossy<T: Decodable>: Decodable {
        let value: T?
        init(from decoder: Decoder) throws { value = try? T(from: decoder) }
    }
}
