#if DEBUG
import KithKit
import SwiftUI

/// The Release page of the designer's spec over invented content: the blocks are `kernel/kinds/release/sample.json`,
/// the rest is made up here. A fake computer for screenshots and previews; never anyone's real work.
/// `-kithDemoScreens work-bound` (Work with a glance) and `work-release` (the page itself).
public final class ProjectPageDemoHost: WorkHost, @unchecked Sendable {
    public init() {}

    public func workItems(project: String?, agent: String?) async throws -> WorkAnswer { ProjectPageDemo.answer() }

    public func projectPage(project: String) async throws -> HostContract.ProjectPage {
        project == "kith" ? ProjectPageDemo.page() : ProjectPageDemo.unbound(project)
    }
}

public enum ProjectPageDemo {
    static let now = Int64(Date().timeIntervalSince1970 * 1000)
    static let kith = WorkProject(id: "kith", name: "Kith")
    static let release = HostContract.PageKind(id: "kith/release", title: "Release")

    /// The sample's blocks by section id, as the host would send them (each with the id and fallback the host adds).
    static let blocks: [String: [Blocks.Block]] = {
        let json = #"""
{
 "glance": [
  {
   "type": "progress",
   "label": "Since 0.1.4",
   "done": 14,
   "total": 16,
   "unit": "PRs",
   "id": "glance-0",
   "fallback": "Since 0.1.4: 14 of 16"
  }
 ],
 "next": [
  {
   "type": "progress",
   "label": "Since 0.1.4",
   "done": 14,
   "total": 16,
   "unit": "PRs",
   "id": "next-0",
   "fallback": "Since 0.1.4: 14 of 16"
  },
  {
   "type": "metric",
   "items": [
    {
     "label": "Merged",
     "value": "14"
    },
    {
     "label": "Open",
     "value": "2"
    },
    {
     "label": "Main",
     "value": "Pass",
     "delta": "CI passing",
     "tone": "good"
    }
   ],
   "id": "next-1",
   "fallback": "Merged 14, Open 2, Main Pass"
  }
 ],
 "changes": [
  {
   "type": "rows",
   "items": [
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Topic dividers in main chat",
     "trail": "#1500"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Work lists every topic",
     "trail": "#1501"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Extensions catalogue is back",
     "trail": "#1502"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "bug"
     },
     "title": "Fix room seat after a rename",
     "trail": "#1503"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Composio apps connect",
     "trail": "#1504"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Keys and accounts settings page",
     "trail": "#1505"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "bug"
     },
     "title": "Fix empty key on the keys page",
     "trail": "#1506"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Block renderers for iOS",
     "trail": "#1507"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Blocks validator in Rust",
     "trail": "#1508"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Single-key delete for connectors",
     "trail": "#1509"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Desktop agent page",
     "trail": "#1510"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "code"
     },
     "title": "Agent page on iOS",
     "trail": "#1511"
    }
   ],
   "id": "changes-0",
   "fallback": "Topic dividers in main chat, Work lists every topic, Extensions catalogue is back"
  },
  {
   "type": "text",
   "md": "and 2 more",
   "style": "note",
   "id": "changes-1",
   "fallback": "and 2 more"
  }
 ],
 "checks": [
  {
   "type": "facts",
   "items": [
    {
     "label": "CI on main",
     "value": "Passing",
     "tone": "good"
    },
    {
     "label": "Latest release",
     "value": "0.1.4"
    },
    {
     "label": "Open PRs",
     "value": "2"
    },
    {
     "label": "Drafts",
     "value": "1"
    }
   ],
   "id": "checks-0",
   "fallback": "CI on main: Passing, Latest release: 0.1.4, Open PRs: 2, Drafts: 1"
  }
 ],
 "released": [
  {
   "type": "rows",
   "items": [
    {
     "lead": {
      "kind": "icon",
      "icon": "package"
     },
     "title": "0.1.4",
     "trail": "25 Nov",
     "sub": "22 PRs"
    },
    {
     "lead": {
      "kind": "icon",
      "icon": "package"
     },
     "title": "0.1.3",
     "trail": "11 Nov",
     "sub": "17 PRs"
    }
   ],
   "id": "released-0",
   "fallback": "0.1.4, 0.1.3"
  }
 ]
}
"""#
        return (try? JSONDecoder().decode([String: [Blocks.Block]].self, from: Data(json.utf8))) ?? [:]
    }()

    static func section(_ id: String, _ title: String, place: Blocks.Place = .page, minutes: Int64, freshFor: Int64 = 3_600_000,
                        empty: String? = nil) -> HostContract.PageSection {
        .init(id: id, title: title, place: place, source: .blocks, blocks: blocks[id], state: .filled,
              at: now - minutes * 60_000, freshFor: freshFor, empty: empty)
    }

    public static func page() -> HostContract.ProjectPage {
        .init(project: HostContract.WorkProject(id: "kith", name: "Kith"), kind: release, when: "after each merge", bound: true, rev: 1, agent: "otto", sections: [
            section("glance", "Next release", place: .glance, minutes: 6),
            section("next", "Next release", minutes: 6),
            section("changes", "What\u{2019}s in it", minutes: 6),
            section("checks", "Checks", minutes: 6),
            // Filled yesterday and good for a day: the one stale section, as the render shows.
            section("released", "Released", minutes: 30 * 60, freshFor: 86_400_000, empty: "Nothing released from this project yet."),
        ])
    }

    static func unbound(_ project: String) -> HostContract.ProjectPage {
        .init(project: HostContract.WorkProject(id: project, name: project), kind: .init(id: "kith/topics", title: "Topics"), bound: false, rev: 0, sections: [])
    }

    static func topic(_ id: String, _ title: String, _ agents: [String], ask: WorkTopic.Ask? = nil, minutes: Int64) -> WorkTopic {
        WorkTopic(id: id, title: title, project: kith, agents: agents, ask: ask, msgCount: 6, updatedAt: now - minutes * 60_000)
    }

    /// Work: Kith bound to Release with its glance, then today's invented projects.
    public static func answer() -> WorkAnswer {
        let ask = WorkTopic.Ask(text: "Ship 0.1.5 to TestFlight tonight?", entryId: "ask-q", chat: "otto")
        let topics = [
            topic("k1", "Ship 0.1.5", ["otto", "mira"], ask: ask, minutes: 12),
            topic("k2", "Share sheet", ["otto"], minutes: 70),
            topic("k3", "Project page spec", ["mira"], minutes: 130),
            topic("k4", "Budget field", ["juno"], minutes: 300),
            topic("k5", "Tide table", ["otto"], minutes: 600),
            topic("k6", "Onboarding copy", ["mira"], minutes: 900),
            topic("k7", "Widget refresh", ["juno"], minutes: 2_000),
            topic("k8", "Keys list", ["otto", "juno"], minutes: 3_000),
            topic("k9", "Old branch cleanup", ["otto"], minutes: 9_000),
        ]
        var work = WorkDemo.answer()
        work.sections.insert(.init(project: kith, topics: topics, kind: release, glance: blocks["glance"]), at: 0)
        return work
    }

    /// The question the page's Waiting on you shows, as the host lists an agent's open ask.
    static func question() -> Entry? {
        func option(_ id: String, _ name: String) -> [String: Any] { ["optionId": id, "name": name, "kind": "allow_once"] }
        let json: [String: Any] = ["id": "ask-q", "seq": 1, "botId": "otto", "rev": 10, "kind": "permission", "turn": 1,
                                   "data": ["status": "pending", "title": "Ship 0.1.5 to TestFlight tonight?", "toolName": "AskUserQuestion",
                                            "agent": "otto", "options": [option("ship", "Ship tonight"), option("later", "Tomorrow 9:00")]],
                                   "createdAt": now - 12 * 60_000, "updatedAt": now - 12 * 60_000]
        return (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(Entry.self, from: $0) }
    }

    @MainActor
    public static func make() -> WorkSource {
        let host = ProjectPageDemoHost()
        let bots = Dictionary(uniqueKeysWithValues: FeedDemo.bots.map { ($0.id, $0) })
        let parts = FeedDemo.make()
        if let entry = question() { parts.feed.askEvent(entry) }
        return WorkSource(id: "demo", hostName: "Studio Mac", work: WorkStore(host: { host }), bots: { bots },
                          live: { ["k1": ["otto"]] }, askSource: parts.asks)
    }
}

private struct ProjectPagePreviewHost: View {
    let source = ProjectPageDemo.make()
    var body: some View {
        NavigationStack { WorkView(sources: [source]) }
    }
}

#Preview("Work with a glance, light") { ProjectPagePreviewHost().preferredColorScheme(.light) }
#Preview("Work with a glance, dark") { ProjectPagePreviewHost().preferredColorScheme(.dark) }
#endif
