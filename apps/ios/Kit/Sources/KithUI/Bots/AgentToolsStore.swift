import KithKit
import Observation
import SwiftUI

/// The connectors one kith agent holds. Every change goes through the host's kith* calls (the CLI); the list is read
/// again after each, never patched here. Same calls as the desktop's AgentTools.
@MainActor @Observable
final class AgentToolsStore {
    enum Load { case loading, loaded, failed(String), tooOld }

    let botId: String
    private(set) var load = Load.loading
    private(set) var connectors: [KithAgentConnector] = []
    private(set) var available: [KithAvailableConnector] = []
    /// Why the agent's own list couldn't be read (the CLI's sentence), shown beside what did load.
    private(set) var readError: String?
    /// Connector names whose call is running, so a double tap does nothing.
    private(set) var busy: Set<String> = []
    private(set) var changeError: String?

    init(botId: String) { self.botId = botId }

    /// Installed connectors the agent doesn't have yet.
    var addable: [KithAvailableConnector] {
        let held = Set(connectors.map(\.name))
        return available.filter { !held.contains($0.name) }
    }

    /// What a row calls the connector: the catalogue's title (GitHub, Notion), else the id with a capital. Reads
    /// `available` each time, so rows change when the catalogue loads.
    func title(of connector: KithAgentConnector) -> String {
        if let known = available.first(where: { $0.name == connector.name }), known.display != nil { return known.title }
        return connector.name.capitalisedFirst
    }

    func refresh(_ model: BotStore) async {
        #if DEBUG
        if ConnectorsDemo.on || DemoScreens.name == "agent" {
            connectors = ConnectorsDemo.agentConnectors
            available = ConnectorsDemo.available
            load = .loaded
            return
        }
        #endif
        do {
            let client = try await model.ready()
            let tools = try await client.kithTools(botId: botId)
            connectors = tools.connectors
            readError = tools.connectorsError
            // The catalog is a second read: if it fails the agent's own list still shows.
            available = (try? await client.kithConnectorsAvailable()) ?? available
            load = .loaded
        } catch where isUnknownMethod(error) {
            load = .tooOld
        } catch {
            load = .failed(error.localizedDescription)
        }
    }

    func connect(_ name: String, _ model: BotStore) async { await change(name, model) { try await $0.kithConnect(botId: $1, connector: name) } }
    func disconnect(_ name: String, _ model: BotStore) async { await change(name, model) { try await $0.kithDisconnect(botId: $1, connector: name) } }

    private func change(_ name: String, _ model: BotStore, _ op: (HostClient, String) async throws -> Void) async {
        guard !busy.contains(name) else { return }
        busy.insert(name)
        changeError = nil
        do { try await op(try await model.ready(), botId) } catch { changeError = error.localizedDescription }
        await refresh(model)
        busy.remove(name)
    }
}
