#if DEBUG
import KithKit
import SwiftUI

/// Obvious fakes for the connector screenshots: `-kithDemoScreens keys-accounts`, `keys-connector`, `extensions`,
/// `who-can-use`, `installed` and `agent-connectors`. Nothing here connects to a host.
enum ConnectorsDemo {
    static let screens: Set<String> = ["keys-accounts", "keys-connector", "extensions", "who-can-use", "installed", "agent-connectors"]
    static var on: Bool { DemoScreens.name.map(screens.contains) ?? false }
    static let connectorId = "notion"

    private static func decode<T: Decodable>(_ json: String) -> T? { try? JSONDecoder().decode(T.self, from: Data(json.utf8)) }

    static var installed: [InstalledConnector] {
        decode("""
        [{"id":"notion","name":"Notion","description":"Pages and databases","registryName":"com.notion/mcp","kind":"local","command":"npx",
          "keys":["NOTION_TOKEN"],"keyStatus":[{"name":"NOTION_TOKEN","set":true,"op":false}],"auth":"none"},
         {"id":"slack","name":"Slack","description":"Channels and messages","registryName":"com.slack/mcp","kind":"remote","url":"https://api.example.com/mcp",
          "keys":["Authorization"],"keyStatus":[{"name":"Authorization","set":true,"op":true}],"auth":"none"},
         {"id":"linear","name":"Linear","description":"Issues and projects","registryName":"app.linear/mcp","kind":"remote",
          "keys":[],"keyStatus":[],"auth":"signedOut"},
         {"id":"files","name":"Files","description":"Local files","kind":"local","command":"npx",
          "keys":["ROOT_DIR"],"keyStatus":[{"name":"ROOT_DIR","set":false,"op":false}],"auth":"none"}]
        """) ?? []
    }

    static var available: [KithAvailableConnector] {
        [KithAvailableConnector(name: "notion", display: "Notion", connected: ["coder", "designer"]),
         KithAvailableConnector(name: "slack", display: "Slack", connected: ["coder"]),
         KithAvailableConnector(name: "linear", display: "Linear", auth: "signedOut", connected: ["designer"]),
         KithAvailableConnector(name: "files", display: "Files", connected: [])]
    }

    static var skills: [InstalledSkill] {
        decode("""
        [{"id":"pdf","name":"pdf","description":"Read and fill PDF files","source":"anthropics/skills","path":"/skills/pdf"}]
        """) ?? []
    }

    static var modelAccounts: [HarnessAccount] {
        [HarnessAccount(id: "claude", harness: "claude", windows: [.init(name: "seven_day", percent: 38)]),
         HarnessAccount(id: "codex", harness: "codex")]
    }

    static var composio: ComposioStatus? { decode(#"{"configured":true,"keyUrl":"https://platform.composio.dev"}"#) }

    static var agentConnectors: [KithAgentConnector] {
        [KithAgentConnector(name: "notion", description: "Pages and databases"), KithAgentConnector(name: "slack", description: "Channels and messages")]
    }

    @MainActor static func seed(_ store: BotStore) {
        store.installedConnectors = installed
        store.installedSkills = skills
    }

    /// Demo agents the sheets can name: coder and designer hold Notion, personal does not.
    @MainActor static func seedBots(_ store: BotStore) {
        for (agent, color) in [("coder", "cyan"), ("designer", "violet"), ("personal", "amber")] {
            let json: [String: Any] = [
                "id": "\(agent)-hq", "name": agent.capitalized, "kind": "agent", "rev": 1, "status": "idle", "unread": 0, "members": [String](),
                "pinned": false, "lastAt": 0, "avatarColor": "kith:\(color)", "backend": "claude", "hqAgent": agent,
            ]
            if let bot = (try? JSONSerialization.data(withJSONObject: json)).flatMap({ try? JSONDecoder().decode(Bot.self, from: $0) }) {
                store.bots[bot.id] = bot
            }
        }
    }
}

/// `-kithDemoScreens keys-accounts` and `keys-connector`: the Keys and accounts page, or one connector's keys.
public struct DemoKeysScreen: View {
    let store: BotStore
    let screen: String
    @State private var keys: KeysStore

    public init(store: BotStore, screen: String) {
        self.store = store
        self.screen = screen
        _keys = State(initialValue: KeysStore(store: store))
        ConnectorsDemo.seedBots(store)
    }

    public var body: some View {
        KeysAndAccountsView(keys: keys, hostName: store.hostName, route: screen == "keys-connector" ? .connector(ConnectorsDemo.connectorId) : nil)
    }
}

/// `-kithDemoScreens extensions` and `installed`: the Extensions page, or its Installed list.
public struct DemoExtensionsScreen: View {
    let store: BotStore

    public init(store: BotStore) {
        self.store = store
        ConnectorsDemo.seedBots(store)
    }

    public var body: some View { MarketplaceView().environment(store) }
}

/// `-kithDemoScreens who-can-use`: the sheet after installing Notion.
public struct DemoWhoCanUseScreen: View {
    let store: BotStore
    @State private var grants = ConnectorGrantStore(ids: [ConnectorsDemo.connectorId])

    public init(store: BotStore) {
        self.store = store
        ConnectorsDemo.seedBots(store)
    }

    public var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Notion")
            WhoCanUseIt(title: "Notion", store: grants)
        }
        .background(Palette.background)
        .environment(store)
    }
}
#endif
