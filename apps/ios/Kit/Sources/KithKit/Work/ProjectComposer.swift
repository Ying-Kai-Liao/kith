import Foundation
import Observation

/// The box at the foot of a bound project page: "Ask about Kith…". A message goes to the kind's owner agent (coder for
/// Release) with the project attached, as a new message in that project; an @ chip changes the agent. Nothing is
/// routed by the computer: the person sees who it goes to before it goes.
@MainActor
@Observable
public final class ProjectComposer {
    public struct Agent: Identifiable, Hashable, Sendable {
        /// The kith agent id.
        public let id: String
        public let name: String
    }

    public struct Sent: Equatable, Sendable {
        public var agent: String
        public var chat: String
    }

    public let project: String
    public private(set) var text = ""
    /// The agent the person tapped; it wins over the owner.
    public private(set) var tag: String?
    public private(set) var sending = false
    public private(set) var sent: Sent?
    public var error: String?

    @ObservationIgnored private let owner: String?
    @ObservationIgnored private let chats: @MainActor () -> [Bot]
    @ObservationIgnored private let startChat: @MainActor (String) async throws -> Bot
    @ObservationIgnored private let post: @MainActor (_ botId: String, _ text: String, _ project: String, _ nonce: String) async throws -> Void

    /// `owner`: the page's filler, a bot id or a kith agent id. `post` is the host's `send` with the project.
    public init(project: String, owner: String?, chats: @escaping @MainActor () -> [Bot],
                startChat: @escaping @MainActor (String) async throws -> Bot,
                post: @escaping @MainActor (_ botId: String, _ text: String, _ project: String, _ nonce: String) async throws -> Void) {
        self.project = project
        self.owner = owner
        self.chats = chats
        self.startChat = startChat
        self.post = post
    }

    public var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// The agents an @ chip can name: the owner's kith agents, one each.
    public var agents: [Agent] {
        var seen = Set<String>()
        // The chats come from a dictionary: by name, so the chips never change places between renders.
        return chats().sorted { ($0.name, $0.id) < ($1.name, $1.id) }.compactMap { bot in
            guard !bot.isGroup, let id = bot.hqAgent, seen.insert(id).inserted else { return nil }
            return Agent(id: id, name: bot.name)
        }
    }

    /// The kind's agent as a kith agent id, whichever of the two ids the page named it by.
    var ownerAgent: String? {
        guard let owner else { return nil }
        return chats().first { !$0.isGroup && ($0.id == owner || $0.hqAgent == owner) }?.hqAgent ?? owner
    }

    /// Who the message goes to: the tapped chip, else the kind's owner. Nil on a page with neither.
    public var target: String? { tag ?? ownerAgent }

    public func name(of agent: String) -> String { agents.first { $0.id == agent }?.name ?? agent }

    public var canSend: Bool { !trimmed.isEmpty && target != nil && !sending }

    public func edit(_ new: String) {
        text = new
        sent = nil
        error = nil
    }

    /// Taps an @ chip; tapping the tapped one again goes back to the owner.
    public func choose(_ agent: String) { tag = tag == agent ? nil : agent }

    /// Opens (or reuses) the chat with the agent and sends with the project; the box clears only when it went.
    public func send() async {
        guard canSend, let agent = target else { return }
        let words = trimmed
        sending = true
        error = nil
        defer { sending = false }
        do {
            let existing = chats().first { !$0.isGroup && ($0.hqAgent == agent || $0.id == agent) }
            let chat: String
            if let existing { chat = existing.id } else { chat = try await startChat(agent).id }
            try await post(chat, words, project, UUID().uuidString)
            text = ""
            tag = nil
            sent = Sent(agent: agent, chat: chat)
        } catch {
            self.error = error.localizedDescription
        }
    }
}
