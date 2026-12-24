#if DEBUG
import KithKit
import SwiftUI

/// The `-kithDemoScreens agent`, `agent-settings` and `agent-memory` shots: the agent sheet over a fixed hq bot
/// and a fixed kith answer. Nothing connects; `KithInfoStore.load` takes the seeded answer.
public enum DemoAgent {
    public static let botId = "coder-hq"

    /// The sheet's tab for a demo screen name.
    static func tab(_ screen: String) -> DetailsTab {
        switch screen {
        case "agent-memory", "agent-memory-history": .memory
        case "agent-settings": .settings
        case "agent-access": .access
        default: .details
        }
    }

    /// Made-up spend for the page's Usage and Limit rows; nil until the demo shots need one.
    /// The agent page's own page for a demo screen name; nil is the page itself.
    static func subpage(_ screen: String) -> AgentSubpage? {
        switch screen {
        case "agent-advanced", "agent-advanced-more": .advanced
        case "agent-permissions": .permissions
        case "agent-keys", "agent-keys-give", "agent-keys-new": .keys
        case "agent-topics": .topics
        case "agent-people": .people
        case "agent-routines": .routines
        case "agent-accounts": .accounts
        case "agent-backups": .backups
        default: nil
        }
    }

    /// Made-up spend for the glance card and the Limit row.
    static var usage: AgentUsage? {
        let json: [String: Any] = ["agent": "coder", "period": "month", "label": "November", "cost": 4.12, "runs": 212, "perRun": 0.02,
                                   "month": 4.12, "monthLabel": "November", "limit": 20, "at": "ask"]
        return (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(AgentUsage.self, from: $0) }
    }

    /// Made-up topics for the glance card and the Topics page: one waits on the owner.
    static var topics: AgentTopics? {
        guard DemoScreens.active else { return nil }
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let ask = WorkTopic.Ask(text: "Should the retry cap be 3 or 5?", entryId: "e1", chat: botId)
        return AgentTopics(count: 3, waiting: 1, newest: [
            WorkTopic(id: "t1", title: "Retry the flaky upload", agents: [botId], ask: ask, updatedAt: now - 600_000, lastLine: "Two options for the retry cap."),
            WorkTopic(id: "t2", title: "Tidy the release notes", agents: [botId], updatedAt: now - 7_200_000, lastLine: "Drafted the November section."),
            WorkTopic(id: "t3", title: "Bump the SDK", agents: [botId], updatedAt: now - 86_400_000, lastLine: "Merged after CI went green."),
        ])
    }

    static func response(for botId: String) -> KithInfoResponse? {
        guard DemoScreens.active, botId == Self.botId else { return nil }
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let schedules: [[String: Any]] = [
            ["id": "digest", "cron": "0 8 * * 1", "task": "Weekly digest", "paused": true,
             "last_status": "failed", "last_run": now - 5 * 86_400_000, "next_run": now + 2 * 86_400_000],
            ["id": "tidy", "cron": "0 3 * * *", "task": "Nightly tidy", "paused": false,
             "last_status": "ok", "last_run": now - 8 * 3_600_000, "next_run": now + 16 * 3_600_000],
        ]
        let json: [String: Any] = [
            "info": [
                "agent": "coder", "description": "Writes and fixes code in your repos.", "harness": "Claude Code 2.1.4",
                "model": "opus", "permission_mode": "default",
                "role": ["intro": "Writes and fixes code in your repos. Opens a PR for every change and never pushes to main."],
                "package": ["version": "1.4", "dirty": false, "unpushed": true],
                "skills": [["name": "thread-writers", "description": "Model-checks one writer per thread", "source": "package"],
                           ["name": "flow", "description": "Runs workers in worktrees", "source": "package"]],
                "tools": ["Bash", "Edit", "Read", "gh"],
                "plugins": ["github", "context7"],
                "mcp_servers": [["name": "GitHub", "kind": "remote", "url": "https://api.githubcopilot.com/mcp"],
                                ["name": "Context7", "kind": "local", "command": "npx -y @upstash/context7-mcp"]],
                "memory": ["files": [["path": "MEMORY.md", "bytes": 900], ["path": "repos.md", "bytes": 2100, "modified": now - 7_200_000], ["path": "style.md", "bytes": 700]],
                           "total_bytes": 3700],
                "projects": [["id": "kith", "files": 41, "modified": now - 3_600_000],
                             ["id": "peace-guardian", "files": 12, "modified": now - 86_400_000]],
                "schedules": schedules,
                "cost": ["today": 0.62, "week": 2.4, "month": 4.12, "all": 31.9, "requests_month": 212,
                         "by_model_month": [["model": "opus", "usd": 3.8], ["model": "sonnet", "usd": 0.32]]],
                "errors": [String: String](),
            ] as [String: Any],
            "fetchedAt": now,
        ]
        return (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(KithInfoResponse.self, from: $0) }
    }
}

/// Presents the agent sheet's content as the whole screen, for the demo shots.
public struct DemoAgentSheet: View {
    let store: BotStore
    let tab: DetailsTab
    let subpage: AgentSubpage?

    public init(store: BotStore, screen: String) {
        self.store = store
        tab = DemoAgent.tab(screen)
        subpage = DemoAgent.subpage(screen)
        let json: [String: Any] = [
            "id": DemoAgent.botId, "name": "Coder", "kind": "agent", "rev": 1, "status": "idle", "unread": 0, "members": [String](),
            "pinned": false, "lastAt": Int64(Date().timeIntervalSince1970 * 1000), "avatarColor": "kith:cyan", "backend": "claude",
            "model": "opus", "hqAgent": "coder", "notify": true, "hidden": DemoScreens.name == "agent-hidden",
        ]
        if let bot = (try? JSONSerialization.data(withJSONObject: json)).flatMap({ try? JSONDecoder().decode(Bot.self, from: $0) }) {
            store.bots[bot.id] = bot
        }
        // builder is what "Ask builder" opens.
        let builder: [String: Any] = ["id": "builder-hq", "name": "Builder", "kind": "agent", "rev": 1, "status": "idle", "unread": 0,
                                      "members": [String](), "pinned": false, "lastAt": 0, "avatarColor": "kith:violet",
                                      "backend": "claude", "hqAgent": "builder"]
        if let bot = (try? JSONSerialization.data(withJSONObject: builder)).flatMap({ try? JSONDecoder().decode(Bot.self, from: $0) }) {
            store.bots[bot.id] = bot
        }
    }

    public var body: some View {
        BotDetailsView(botId: DemoAgent.botId, request: DetailsRequest(tab: tab, subpage: subpage), call: CallAction(blocked: nil) {})
            .environment(store)
            // The Share pill shows when the page has a share sheet to open.
            .environment(\.agentShareSheet, AgentShareSheet { _, _, _ in AnyView(EmptyView()) })
            .tint(Palette.accent)
    }
}

/// Scrolls the agent page for the end and connector shots. It lives inside the page's NavigationStack: a
/// ScrollViewReader outside the stack cannot reach the page's ScrollView, which is why the old shots stayed at the top.
/// `settled` flips once the agent's info has arrived; the page keeps growing for a moment after, so scroll again.
struct DemoAgentScroll: ViewModifier {
    let settled: Bool
    private static let targets: [String: (String, UnitPoint)] = [
        "agent-connectors": ("connections", .top), "agent-end": ("agent-end", .bottom),
        "agent-hidden": ("agent-end", .bottom), "agent-delete-confirm": ("agent-end", .bottom),
    ]

    func body(content: Content) -> some View {
        ScrollViewReader { proxy in
            content.task(id: settled) {
                guard let target = Self.targets[DemoScreens.name ?? ""] else { return }
                for _ in 0..<4 {
                    try? await Task.sleep(for: .seconds(1))
                    proxy.scrollTo(target.0, anchor: target.1)
                }
            }
        }
    }
}
#else
// Release has no DEBUG imports above, so the stub needs its own.
import SwiftUI

struct DemoAgentScroll: ViewModifier {
    let settled: Bool
    func body(content: Content) -> some View { content }
}
#endif
