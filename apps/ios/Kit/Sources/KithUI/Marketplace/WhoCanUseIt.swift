import KithKit
import Observation
import SwiftUI

/// Who has the connectors just installed. An install only puts a connector on the computer; an agent can use it once
/// it is connected (`kithConnect`). Reads `kithConnectorsAvailable` again after every tap, never patches it here.
@MainActor @Observable
final class ConnectorGrantStore {
    /// The connectors installed in this flow (one, or every server of an imported config).
    let ids: [String]
    private(set) var available: [KithAvailableConnector] = []
    /// Bot ids whose connect is running, so a double tap does nothing.
    private(set) var busy: Set<String> = []
    private(set) var error: String?

    init(ids: [String]) { self.ids = ids }

    /// Done when the agent holds every connector of this install.
    func isGranted(_ agent: String) -> Bool {
        !ids.isEmpty && ids.allSatisfy { available.holders(of: $0).contains(agent) }
    }

    func refresh(_ model: BotStore) async {
        #if DEBUG
        if ConnectorsDemo.on { available = ConnectorsDemo.available; return }
        #endif
        do { available = try await model.ready().kithConnectorsAvailable() } catch { self.error = error.localizedDescription }
    }

    /// Takes the connectors off one agent (`kithDisconnect`), then reads the list again.
    func remove(agent: String, _ model: BotStore) async {
        guard let bot = model.bots.values.first(where: { $0.hqAgent == agent }), !busy.contains(bot.id) else { return }
        busy.insert(bot.id)
        error = nil
        #if DEBUG
        if ConnectorsDemo.on {
            try? await Task.sleep(for: .milliseconds(300))
            available = available.map { row in
                ids.contains(row.name) ? KithAvailableConnector(name: row.name, display: row.display, auth: row.auth, connected: row.connected.filter { $0 != agent }) : row
            }
            busy.remove(bot.id)
            return
        }
        #endif
        do {
            let client = try await model.ready()
            for id in ids where available.holders(of: id).contains(agent) { try await client.kithDisconnect(botId: bot.id, connector: id) }
        } catch {
            self.error = error.localizedDescription
        }
        await refresh(model)
        busy.remove(bot.id)
    }

    func grant(_ bot: Bot, _ model: BotStore) async {
        guard let agent = bot.hqAgent, !busy.contains(bot.id), !isGranted(agent) else { return }
        busy.insert(bot.id)
        error = nil
        do {
            let client = try await model.ready()
            for id in ids where !available.holders(of: id).contains(agent) { try await client.kithConnect(botId: bot.id, connector: id) }
        } catch {
            self.error = error.localizedDescription
        }
        await refresh(model)
        busy.remove(bot.id)
    }
}

/// "Who can use it?" after an install: the owner's kith agents, a tap gives one the connector. Skipping is fine.
struct WhoCanUseIt: View {
    let title: String
    let store: ConnectorGrantStore
    /// What happened to it: "installed" says the old words; another verb ("connected") says "<title> is connected" over
    /// "Pick the agents that should have it."
    var verb = "installed"
    @Environment(BotStore.self) private var model

    private var agents: [Bot] {
        model.bots.values.filter { ($0.hqAgent ?? "").isEmpty == false && !$0.isGroup }.sorted { $0.name.localizedCompare($1.name) == .orderedAscending }
    }

    var body: some View {
        CardForm {
            CardSection(footer: "Only your own chats use it. You can add \(title) later from an agent's page.") {
                VStack(alignment: .leading, spacing: 6) {
                    if verb == "installed" {
                        Text("Who can use it?").font(.title3.weight(.semibold))
                        Text("\(title) is installed. Pick the agents that should have it.").foregroundStyle(Palette.secondary)
                    } else {
                        Text("\(title) is \(verb)").font(.title3.weight(.semibold))
                        Text("Pick the agents that should have it.").foregroundStyle(Palette.secondary)
                    }
                }
                .padding(.vertical, 4)
            }
            CardSection("Agents") {
                if agents.isEmpty {
                    SheetNote(text: "No agents yet. Make one from the chats list, then add \(title) on its page.")
                }
                ForEach(agents) { bot in
                    let granted = bot.hqAgent.map(store.isGranted) ?? false
                    Button { Task { await store.grant(bot, model) } } label: {
                        HStack(spacing: 12) {
                            CharacterAvatar(bot: bot, size: 32, animated: false)
                            Text(bot.name).foregroundStyle(Palette.text).lineLimit(1)
                            Spacer(minLength: 8)
                            if store.busy.contains(bot.id) {
                                Spinner()
                            } else {
                                Image(systemName: granted ? "checkmark.circle.fill" : "circle").foregroundStyle(granted ? Palette.accent : Palette.muted)
                            }
                        }
                        .padding(.vertical, 4)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(granted || store.busy.contains(bot.id) || model.isOffline)
                    .accessibilityValue(granted ? "Can use it" : "Not yet")
                }
            }
            if let error = store.error {
                CardSection { Text(error).foregroundStyle(Palette.danger) }
            }
        }
        .task { await store.refresh(model) }
    }
}

/// "Give" on an installed connector that no agent has: the same picker as after an install.
struct GiveConnectorSheet: View {
    let name: String
    var verb = "installed"
    @Environment(BotStore.self) private var model
    @State private var grants: ConnectorGrantStore

    init(connector: String, name: String, verb: String = "installed") {
        self.name = name
        self.verb = verb
        _grants = State(initialValue: ConnectorGrantStore(ids: [connector]))
    }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(name)
            WhoCanUseIt(title: name, store: grants, verb: verb)
        }
        .background(Palette.background)
    }
}
