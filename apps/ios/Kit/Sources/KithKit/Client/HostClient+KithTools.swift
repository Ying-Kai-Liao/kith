import Foundation

/// The agent's connectors through the host's kith* methods (serve/host/src/api/kith_tools.rs), the same calls the desktop makes.
/// Owner only; a host too old to know them answers "unknown method" (`isUnknownMethod`).
public extension HostClient {
    /// The connectors the agent holds, each with the CLI's status. Skills are not asked for here.
    func kithTools(botId: String) async throws -> KithAgentTools {
        struct Body: Encodable { var botId: String; var only: String }
        return try await call("kithTools", Body(botId: botId, only: "connectors"))
    }

    /// Gives the agent a connector (`kith <agent> connect <connector>`). The CLI's error comes back as the error.
    func kithConnect(botId: String, connector: String) async throws {
        struct Body: Encodable { var botId: String; var connector: String }
        let _: Empty = try await call("kithConnect", Body(botId: botId, connector: connector), timeout: 60)
    }

    /// Takes a connector off the agent. The connector stays installed for the others.
    func kithDisconnect(botId: String, connector: String) async throws {
        struct Body: Encodable { var botId: String; var connector: String }
        let _: Empty = try await call("kithDisconnect", Body(botId: botId, connector: connector), timeout: 60)
    }

    /// The connectors installed on this computer, with the agents that have each.
    func kithConnectorsAvailable() async throws -> [KithAvailableConnector] {
        try await call("kithConnectorsAvailable")
    }
}
