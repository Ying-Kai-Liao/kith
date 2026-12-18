#if DEBUG
import KithKit
import SwiftUI

/// Obvious fakes for the connector screenshots: `-kithDemoScreens keys-accounts`, `keys-connector`, `extensions`, `extensions-connectors`,
/// `who-can-use`, `installed`, `agent-connectors` and the `composio-*` ones (apps, connect, connected, manage,
/// manage-signedout). Nothing here connects to a host.
enum ConnectorsDemo {
    static let screens: Set<String> = ["keys-accounts", "keys-connector", "keys-connector-signedout", "keys-connector-oauth", "keys-keychain", "keys-onepassword", "keys-managers", "keys-claude", "keys-service", "extensions", "extensions-end", "chat-apps", "you-extensions", "extensions-skills", "extensions-connectors", "who-can-use", "installed", "agent-connectors", "agent-end", "agent-hidden", "agent-delete-confirm",
                                     "composio-apps", "composio-connect", "composio-connect-fields", "composio-connected", "composio-manage", "composio-manage-signedout"]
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
         {"id":"notion-2","name":"Notion","description":"Pages and databases","registryName":"com.notion/mcp","kind":"remote","url":"https://mcp.example.com/mcp",
          "keys":[],"keyStatus":[],"auth":"signedIn"},
         {"id":"files","name":"Files","description":"Local files","kind":"local","command":"npx",
          "keys":["ROOT_DIR"],"keyStatus":[{"name":"ROOT_DIR","set":false,"op":false}],"auth":"none"},
         {"id":"composio-gmail","name":"Gmail","description":"Send and read email.","kind":"composio","keys":[],"auth":"signedIn",
          "needsSignIn":null,"accountLabel":"kai@example.com"},
         {"id":"composio-googlecalendar","name":"Google Calendar","description":"Events and invites.","kind":"composio","keys":[],"auth":"signedOut",
          "needsSignIn":true,"accountLabel":null}]
        """) ?? []
    }

    static var available: [KithAvailableConnector] {
        [KithAvailableConnector(name: "notion", display: "Notion", connected: ["coder", "designer"]),
         KithAvailableConnector(name: "slack", display: "Slack", connected: ["coder"]),
         KithAvailableConnector(name: "linear", display: "Linear", auth: "signedOut", connected: ["designer"]),
         KithAvailableConnector(name: "notion-2", display: "Notion", auth: "signedIn", connected: ["coder", "designer"]),
         KithAvailableConnector(name: "files", display: "Files", connected: []),
         KithAvailableConnector(name: "composio-gmail", display: "Gmail", connected: ["coder", "designer"]),
         KithAvailableConnector(name: "composio-googlecalendar", display: "Google Calendar", auth: "signedOut", connected: ["designer"])]
    }

    /// The catalogue the Extensions page browses: GitHub and Figma to add, Notion done.
    static var catalogue: [MarketConnector] {
        decode("""
        [{"name":"com.github/mcp","title":"GitHub","description":"Code, issues and reviews","website":"https://github.com","installed":false,"options":[]},
         {"name":"com.figma/mcp","title":"Figma","description":"Read files and comments","website":"https://figma.com","installed":false,"options":[]},
         {"name":"com.posthog/mcp","title":"PostHog","description":"Events and dashboards","website":"https://posthog.com","installed":false,"options":[]},
         {"name":"com.notion/mcp","title":"Notion","description":"Pages and databases","website":"https://notion.so","installed":true,"options":[]}]
        """) ?? []
    }

    static var catalogueSkills: [MarketSkill] {
        decode("""
        [{"source":"pdf","name":"pdf","description":"Read and fill PDF files","installed":true},
         {"source":"docx","name":"docx","description":"Write Word documents","installed":false},
         {"source":"brand","name":"brand-guidelines","description":"Apply a brand's colours and type","installed":false}]
        """) ?? []
    }

    static var backends: [Backend] {
        decode("""
        [{"id":"claude","name":"Claude Code","available":true,"command":"claude","installHint":"","registry":"claude-acp","installed":true,"curated":true,"signedIn":true},
         {"id":"codex","name":"Codex","available":true,"command":"codex","installHint":"","registry":"codex-acp","installed":true,"curated":true,"signedIn":true},
         {"id":"gemini","name":"Gemini","available":false,"command":"gemini","installHint":"","registry":"gemini","installed":false,"curated":true}]
        """) ?? []
    }

    static var skills: [InstalledSkill] {
        decode("""
        [{"id":"pdf","name":"pdf","description":"Read and fill PDF files","source":"anthropics/skills","path":"/skills/pdf"}]
        """) ?? []
    }

    static var modelAccounts: [HarnessAccount] {
        [HarnessAccount(id: "claude", harness: "claude",
                        windows: [.init(name: "seven_day", percent: 38, resetsAt: Date().addingTimeInterval(3 * 86_400)),
                                  .init(name: "five_hour", percent: 24, resetsAt: Date().addingTimeInterval(2 * 3_600))]),
         HarnessAccount(id: "codex", harness: "codex")]
    }

    static var composio: ComposioStatus? { decode(#"{"configured":true,"keyUrl":"https://platform.composio.dev"}"#) }

    /// What `composioToolkits` sends (toolkit rows keep the account inside `connection`): a connected app, a signed-out
    /// one, one nobody has yet, a key-form one and plain ones; the first page has a cursor.
    static func composioPage(search: String, cursor: String?) -> ComposioAppsPage {
        let first = """
        {"items":[
         {"slug":"gmail","name":"Gmail","description":"Send and read email. Works with labels and drafts.",
          "connection":{"id":"ca_demo1","status":"active","accountLabel":"kai@example.com"},"needsSignIn":null},
         {"slug":"googlecalendar","name":"Google Calendar","description":"Events and invites. Find free time.",
          "connection":{"id":"ca_demo2","status":"expired","accountLabel":null},"needsSignIn":true},
         {"slug":"github","name":"GitHub","description":"Code, issues and reviews.",
          "connection":{"id":"ca_demo3","status":"active","accountLabel":null},"needsSignIn":null},
         {"slug":"slack","name":"Slack","description":"Channels and messages. Post as you."},
         {"slug":"mailchimp","name":"Mailchimp","description":"Audiences and campaigns."}],
         "nextCursor":"page2"}
        """
        let second = """
        {"items":[
         {"slug":"linear","name":"Linear","description":"Issues and projects."},
         {"slug":"trello","name":"Trello","description":"Boards and cards."}],"nextCursor":""}
        """
        var page: ComposioAppsPage = decode(cursor == nil ? first : second) ?? ComposioAppsPage()
        if !search.isEmpty { page.items = page.items.filter { $0.name.localizedCaseInsensitiveContains(search) } }
        return page
    }

    /// What connecting an app needs: Mailchimp wants a key, every other app a sign-in page.
    static func connectPlan(_ slug: String) -> ComposioConnect? {
        slug == "mailchimp"
            ? decode(#"{"status":"needsFields","mode":"API_KEY","fields":[{"name":"api_key","label":"API key","description":"From your Mailchimp account.","secret":true,"required":true}]}"#)
            : decode(#"{"status":"redirect","url":"https://example.com/sign-in","connection":"ca_demo"}"#)
    }

    static func app(_ slug: String) -> ComposioApp? {
        installed.compactMap(ComposioApp.init(installed:)).first { $0.slug == slug }
            ?? composioPage(search: "", cursor: nil).items.first { $0.slug == slug }
            ?? composioPage(search: "", cursor: "page2").items.first { $0.slug == slug }
    }

    static var agentConnectors: [KithAgentConnector] {
        // One per state: the page orders them, problems first.
        [KithAgentConnector(name: "notion", description: "Pages and databases"),
         KithAgentConnector(name: "slack", description: "Channels and messages", status: "signed out"),
         KithAgentConnector(name: "github", description: "Repos and issues", status: "not granted"),
         KithAgentConnector(name: "linear", description: "Issues and projects", status: "missing secrets", missing: ["LINEAR_API_KEY"]),
         KithAgentConnector(name: "old-tool", description: "", status: "unknown service")]
    }

    @MainActor static func seed(_ store: BotStore) {
        store.installedConnectors = installed
        store.installedSkills = skills
    }

    /// Demo agents the sheets can name: coder and designer hold Notion, personal does not.
    @MainActor static func seedBots(_ store: BotStore) {
        for (agent, color) in [("coder", "cyan"), ("designer", "violet"), ("personal", "amber")] {
            // The demo roster may already have this agent under its own id: it becomes the holder, not a second one.
            if let id = store.bots.values.first(where: { $0.name.lowercased() == agent })?.id {
                store.bots[id]?.hqAgent = agent
                continue
            }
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

    private var route: KeysRoute? {
        switch screen {
        case "keys-connector": .connector(ConnectorsDemo.connectorId)
        // The problem state: a signed-out connector's page, alert and Sign in first.
        case "keys-connector-signedout": .connector("linear")
        // A sign-in with no keys: the page shows only its state and who has it.
        case "keys-connector-oauth": .connector("notion-2")
        case "keys-keychain": .keychain
        case "keys-onepassword": .onePassword
        case "keys-claude": .model("claude")
        case "keys-service": .service("github")
        default: nil
        }
    }

    public var body: some View {
        KeysAndAccountsView(keys: keys, hostName: store.hostName, route: route, scrollToManagers: screen == "keys-managers")
    }
}

/// `-kithDemoScreens extensions` and `installed`: the Extensions page, or its Installed list.
public struct DemoExtensionsScreen: View {
    let store: BotStore

    public init(store: BotStore) {
        self.store = store
        ConnectorsDemo.seedBots(store)
        if store.hello == nil {
            store.hello = try? JSONDecoder().decode(Hello.self, from: Data(#"{"hostId":"demo","name":"\#(store.hostName)","version":"0.1.0","os":"macOS","rev":1,"backends":[]}"#.utf8))
        }
        store.hello?.backends = ConnectorsDemo.backends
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

/// `-kithDemoScreens composio-connect`, `composio-connected`, `composio-manage` and `composio-manage-signedout`: the
/// real sheets of the Composio flows, fed the demo rows.
public struct DemoComposioScreen: View {
    let store: BotStore
    let screen: String

    public init(store: BotStore, screen: String) {
        self.store = store
        self.screen = screen
        ConnectorsDemo.seedBots(store)
        ConnectorsDemo.seed(store)
    }

    public var body: some View {
        Group {
            switch screen {
            case "composio-connected":
                // Just connected: nobody has Linear yet.
                if let app = ConnectorsDemo.app("linear") { ComposioConnectedPicker(app: app, store: ConnectorGrantStore(ids: [app.connectorId])) }
            case "composio-manage-signedout":
                if let app = ConnectorsDemo.app("googlecalendar") { ComposioManageSheet(app: app) {} }
            case "composio-connect":
                if let app = ConnectorsDemo.app("slack") { ComposioConnectSheet(app: app) {} }
            case "composio-connect-fields":
                if let app = ConnectorsDemo.app("mailchimp") { ComposioConnectSheet(app: app) {} }
            default:
                if let app = ConnectorsDemo.app("gmail") { ComposioManageSheet(app: app) {} }
            }
        }
        .background(Palette.background)
        .environment(store)
    }
}
#endif
