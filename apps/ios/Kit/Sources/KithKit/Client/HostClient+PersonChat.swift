import Foundation

/// The owner's person chats on a computer (serve/host/src/api/person_chats.rs, person_agents.rs). The invited person's
/// own side of a chat is the cloud's, so none of these is hers.
public extension HostClient {
    /// The contacts this computer keeps a chat history for.
    func personChatContactIds() async throws -> [String] {
        let res: HostContract.PersonChats = try await call(.personChats)
        return res.contacts.map(\.contactId)
    }

    /// Sends the owner's text through the computer, which starts the run of every agent the text @-mentions. The cloud
    /// takes it like any other message, so a message the phone already sealed under `msgId` is not doubled.
    func personChatSend(contactId: String, text: String, msgId: String) async throws -> HostContract.PersonChatSent {
        struct Body: Encodable { var contactId: String; var text: String; var msgId: String }
        return try await call(.personChatSend, Body(contactId: contactId, text: text, msgId: msgId), timeout: 60)
    }

    /// The agents the owner brought into this chat, in the order they joined.
    func personChatAgents(contactId: String) async throws -> [HostContract.PersonChatAgent] {
        let res: HostContract.PersonChatAgents = try await call(.personChatAgents, ["contactId": contactId])
        return res.agents
    }

    /// `level` is `ask` or `work`; it applies from the agent's next run.
    func personChatAgentLevel(contactId: String, agent: String, level: String) async throws -> [HostContract.PersonChatAgent] {
        struct Body: Encodable { var contactId: String; var agent: String; var level: String }
        let res: HostContract.PersonChatAgents = try await call(.personChatAgentLevel, Body(contactId: contactId, agent: agent, level: level), timeout: 30)
        return res.agents
    }

    func personChatAgentRemove(contactId: String, agent: String) async throws -> [HostContract.PersonChatAgent] {
        let res: HostContract.PersonChatAgents = try await call(.personChatAgentRemove, ["contactId": contactId, "agent": agent], timeout: 30)
        return res.agents
    }
}
