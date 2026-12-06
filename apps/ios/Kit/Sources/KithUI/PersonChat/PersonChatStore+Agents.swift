import KithKit
import Foundation

/// What a person chat asks of the owner's computer; `HostClient` answers it, a fake does in tests.
public protocol PersonChatHost: Sendable {
    func send(contactId: String, text: String, msgId: String) async throws
    func agents(contactId: String) async throws -> [HostContract.PersonChatAgent]
    func setLevel(contactId: String, agent: String, level: String) async throws -> [HostContract.PersonChatAgent]
    func remove(contactId: String, agent: String) async throws -> [HostContract.PersonChatAgent]
    /// Shares agents with a person: the Mac makes the card and sends it. The same `requestId` is the same card.
    func shareAgent(userId: String, agents: [HostContract.ShareAgentItem], requestId: String) async throws -> HostContract.ShareAgentResult
    /// Lifts the Mac's own removal row for this account (the cloud undo doesn't reach a live contact whose revocation stands).
    func unrevokePerson(userId: String) async throws
}

extension PersonChatHost {
    /// A host that can't share (an older one, or a test fake that doesn't care).
    public func shareAgent(userId: String, agents: [HostContract.ShareAgentItem], requestId: String) async throws -> HostContract.ShareAgentResult {
        throw HostError.http(404, "Update Kith on your Mac to share agents.")
    }

    public func unrevokePerson(userId: String) async throws {
        throw HostError.http(404, "Update Kith on your Mac to add people back.")
    }
}

extension HostClient: PersonChatHost {
    public func send(contactId: String, text: String, msgId: String) async throws {
        _ = try await personChatSend(contactId: contactId, text: text, msgId: msgId)
    }

    public func agents(contactId: String) async throws -> [HostContract.PersonChatAgent] {
        try await personChatAgents(contactId: contactId)
    }

    public func setLevel(contactId: String, agent: String, level: String) async throws -> [HostContract.PersonChatAgent] {
        try await personChatAgentLevel(contactId: contactId, agent: agent, level: level)
    }

    public func remove(contactId: String, agent: String) async throws -> [HostContract.PersonChatAgent] {
        try await personChatAgentRemove(contactId: contactId, agent: agent)
    }

    public func shareAgent(userId: String, agents: [HostContract.ShareAgentItem], requestId: String) async throws -> HostContract.ShareAgentResult {
        try await call(.shareAgent, HostContract.ShareAgentParams(userId: userId, agents: agents, requestId: requestId), timeout: 60)
    }

    public func unrevokePerson(userId: String) async throws {
        let _: Empty = try await call("unrevokePerson", ["userId": userId], timeout: 60)
    }
}

/// An agent's level in a chat. `ask` answers and changes nothing; `work` does the work asked for there.
public enum PersonChatLevel: String, CaseIterable, Sendable {
    case ask, work

    public init(_ raw: String) { self = raw == "work" ? .work : .ask }
    public var title: String { self == .work ? "Work" : "Ask" }
}

extension PersonChatStore {
    /// Whether the chat takes agents at all: the contact is live and not paused, and this is the owner's phone.
    public func takesAgents(_ contactId: String) -> Bool {
        guard let contact = contact(contactId), contact.role == .inviter else { return false }
        return contact.live && contact.paused != true
    }

    /// The level an agent is at now: what the computer last said, else what its join line said.
    public func level(of agent: String, in contactId: String) -> PersonChatLevel? {
        if let row = agents[contactId]?[agent] { return PersonChatLevel(row.level) }
        return nil
    }

    /// Asks the computer which agents are in the chat. A failure leaves what was known.
    public func loadAgents(_ contactId: String) async {
        guard takesAgents(contactId), let host = await hostFor?(contactId), let rows = try? await host.agents(contactId: contactId) else { return }
        note(rows, in: contactId)
    }

    /// Sets an agent's level. Tapping the one it is already at, or while a call for it is out, does nothing.
    @discardableResult
    public func setLevel(_ level: PersonChatLevel, of agent: String, in contactId: String) async -> Bool {
        let key = contactId + "/" + agent
        guard takesAgents(contactId), self.level(of: agent, in: contactId) != level, !levelCalls.contains(key) else { return false }
        levelCalls.insert(key)
        defer { levelCalls.remove(key) }
        error = nil
        guard let host = await hostFor?(contactId) else {
            error = "Couldn't reach your computer. Try again."
            return false
        }
        do {
            note(try await host.setLevel(contactId: contactId, agent: agent, level: level.rawValue), in: contactId)
            return true
        } catch {
            self.error = "Couldn't change what \(agent) can do. Try again."
            return false
        }
    }

    /// Takes an agent out of the chat. Asking for it again with an @ brings it in as new, with a new join line.
    @discardableResult
    public func removeAgent(_ agent: String, from contactId: String) async -> Bool {
        let key = contactId + "/" + agent
        guard takesAgents(contactId), !levelCalls.contains(key) else { return false }
        levelCalls.insert(key)
        defer { levelCalls.remove(key) }
        error = nil
        guard let host = await hostFor?(contactId) else {
            error = "Couldn't reach your computer. Try again."
            return false
        }
        do {
            note(try await host.remove(contactId: contactId, agent: agent), in: contactId)
            return true
        } catch {
            self.error = "Couldn't remove \(agent) from this chat. Try again."
            return false
        }
    }

    private func note(_ rows: [HostContract.PersonChatAgent], in contactId: String) {
        agents[contactId] = Dictionary(rows.map { ($0.agent, $0) }, uniquingKeysWith: { _, new in new })
    }

    /// Sends a message that @'s an agent through the computer, which starts the agent's run. The computer seals it to the
    /// contact like any message, so the phone's copy comes back from the cloud under the same id. Nil when the message
    /// doesn't need it (no @ of an agent of the owner's, or the invited person's phone).
    func sendThroughComputer(_ item: PersonChatItem, contactId: String) async -> PersonChatItem.Delivery? {
        guard contact(contactId)?.role == .inviter, !PersonChatMentions.agents(in: item.text, among: mentionable).isEmpty else { return nil }
        guard let host = await hostFor?(contactId) else {
            error = "Couldn't reach your computer, so the agent can't answer. Try again."
            return .failed
        }
        do {
            try await host.send(contactId: contactId, text: item.text, msgId: item.id)
            return .sent
        } catch let error as URLError where Self.isOffline(error) {
            return .waiting
        } catch {
            self.error = "Couldn't send that to your computer. Try again."
            return .failed
        }
    }
}
