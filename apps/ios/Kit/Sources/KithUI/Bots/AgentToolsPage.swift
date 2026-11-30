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

    func refresh(_ model: BotStore) async {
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

/// The agent's "Tools and connectors" page: what it holds with a status and Remove, and Add from the installed ones.
struct AgentToolsPage: View {
    let store: AgentToolsStore
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            switch store.load {
            case .loading: CardSection { SheetNote(text: "Loading…") }
            case .tooOld: SheetNote(text: "This computer's Kith is too old for this.")
            case .failed(let message): CardSection { SheetNote(text: "Couldn't read the connectors: \(message)", danger: true) }
            case .loaded: loaded
            }
            if let error = store.changeError {
                Text("Not changed: \(error)").font(.footnote).foregroundStyle(Palette.danger)
            }
        }
        .task { await store.refresh(model) }
    }

    @ViewBuilder private var loaded: some View {
        CardSection("Connectors", footer: model.isOffline ? "\(model.hostName) is offline, so these can't change now." : "Only your own chats use it.") {
            if let why = store.readError { SheetNote(text: "Couldn't read all of them: \(why)", danger: true) }
            if store.connectors.isEmpty {
                SheetNote(text: "No connectors yet")
            }
            ForEach(store.connectors) { c in
                SheetRow(icon: "link", title: c.name, detail: c.statusText) {
                    if store.busy.contains(c.name) {
                        ProgressView().controlSize(.small)
                    } else {
                        IconButton("Remove", systemImage: "trash") { Task { await store.disconnect(c.name, model) } }
                            .disabled(model.isOffline)
                    }
                }
            }
        }
        CardSection("Add a connector") {
            if store.addable.isEmpty {
                SheetNote(text: store.available.isEmpty ? "None installed yet. Install one from Extensions." : "Every installed connector is already added.")
            }
            ForEach(store.addable) { c in
                Button { Task { await store.connect(c.name, model) } } label: {
                    SheetRow(icon: "plus.circle", title: c.title, detail: c.auth, accent: true) {
                        if store.busy.contains(c.name) { ProgressView().controlSize(.small) }
                    }
                }
                .buttonStyle(.plain)
                .disabled(model.isOffline || store.busy.contains(c.name))
            }
        }
    }
}
