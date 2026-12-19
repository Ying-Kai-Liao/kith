import KithKit
import Observation
import SwiftUI

/// What a connection row says and offers, from the CLI's status words. "Missing permission" is not reported by the host yet.
enum ConnectionState: Equatable {
    case connected, notConnected, signedOut, needsKey, gone
    /// A word from a newer kith: shown as it is, opens the page.
    case other

    var word: String {
        switch self {
        case .connected: "Connected"
        case .notConnected: "Not connected"
        case .signedOut: "Signed out"
        case .needsKey: "Needs a key"
        case .gone: "Gone"
        case .other: ""
        }
    }

    /// The pill at the row's right; nil is a chevron (the row opens its page).
    var pill: String? {
        switch self {
        case .notConnected: "Connect"
        case .signedOut: "Reconnect"
        case .needsKey: "Add key"
        case .connected, .gone, .other: nil
        }
    }
}

extension KithAgentConnector {
    var connectionState: ConnectionState {
        switch status {
        case "ok": .connected
        case "not granted": .notConnected
        case "signed out": .signedOut
        case "missing secrets": .needsKey
        case "unknown service", "no such profile": .gone
        default: .other
        }
    }

    /// The row's second line, after the state word.
    func connectionDetail(agent: String) -> String {
        switch connectionState {
        case .connected: description
        case .notConnected: "\(agent) asks for it"
        case .signedOut: "Sign in to use it"
        case .needsKey: missing.isEmpty ? "Needs a key" : "Needs \(missing.joined(separator: ", "))"
        case .gone: "Not on this Mac any more"
        case .other: statusText
        }
    }

    /// A Composio app's slug; its connector id is "composio-<slug>".
    var composioSlug: String? { name.hasPrefix("composio-") ? String(name.dropFirst("composio-".count)) : nil }
}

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
    /// A sign-in from a row: running, or ended without the connector connecting. Closing the sign-in sheet clears it.
    enum Attempt { case connecting, failed }
    private(set) var attempts: [String: Attempt] = [:]

    init(botId: String) { self.botId = botId }

    /// Installed connectors the agent doesn't have yet.
    var addable: [KithAvailableConnector] {
        let held = Set(connectors.filter(\.isGranted).map(\.name))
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

    /// Connect or Reconnect from a row (native connectors): the system sign-in sheet when `signIn`, then the grant to this
    /// agent when it doesn't hold it yet. A second tap while one runs does nothing.
    func connectFromRow(_ name: String, signIn: Bool, flow: ConnectorSignInFlow, _ model: BotStore) async {
        guard attempts[name] != .connecting, !busy.contains(name) else { return }
        attempts[name] = .connecting
        do {
            if signIn, try await !flow.signIn(name) {
                attempts[name] = nil
                return
            }
            if connectors.first(where: { $0.name == name })?.isGranted == false {
                try await model.ready().kithConnect(botId: botId, connector: name)
            }
            attempts[name] = nil
        } catch {
            attempts[name] = .failed
        }
        await refresh(model)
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
