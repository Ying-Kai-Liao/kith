#if DEBUG
import Foundation
import KithKit

/// The topic demos (`-kithDemoScreens mainchat | topic-routine | topic-agents | topic-ask`): invented chats, never anyone's
/// real ones, shaped like a real host's entries (`topicId`, `aside`).
public enum DemoTopics {
    public static let routine = "job-archive"
    public static let agents = "pr-migrations"
    public static let ask = "ask-crop"
    /// The message the `feed-open-room` demo's Feed post points at, in the `agents` room.
    public static let feedTargetEntry = "ag-7"

    /// The topic a `topic-*` demo opens, nil for any other screen.
    public static func topic(for screen: String) -> String? {
        switch screen {
        case "topic-routine": routine
        case "topic-agents": agents
        case "topic-ask": ask
        case "feed-open-room": agents
        default: nil
        }
    }

    public static func seeds(_ screen: String?) -> Bool { screen == "mainchat" || screen == "mainchat-top" || screen == "feed-open-room" || screen?.hasPrefix("topic-") == true }

    private static func decode<T: Decodable>(_ json: [String: Any]) -> T? {
        (try? JSONSerialization.data(withJSONObject: json)).flatMap { try? JSONDecoder().decode(T.self, from: $0) }
    }

    /// Answers a room's reads from the demo's own entries, newest page first like the host.
    final class Host: TopicHost, @unchecked Sendable {
        let entries: [Entry]
        init(_ entries: [Entry]) { self.entries = entries }
        func topicEntries(topicId: String, before: Int64?, limit: Int) async throws -> [Entry] {
            let mine = entries.filter { $0.topicId == topicId && $0.seq < (before ?? .max) }.sorted { $0.seq < $1.seq }
            return Array(mine.suffix(limit))
        }
    }

    private static func bot(_ id: String, _ name: String, color: String, now: Int64, working: [WorkingLane] = [], activity: String = "") -> Bot? {
        decode(["id": id, "name": name, "kind": "agent", "hqAgent": id, "rev": 1, "status": working.isEmpty ? "idle" : "working", "unread": 0,
                "members": [String](), "pinned": false, "lastAt": now, "avatarColor": color, "backend": "claude", "cwd": "/Users/kai/kith",
                "activity": activity,
                "workingLanes": working.map { ["chat": $0.chat, "thread": $0.thread as Any] }])
    }

    @MainActor
    static func seed(_ store: BotStore, now: Int64) {
        let screen = DemoScreens.name
        let minute: Int64 = 60_000
        let topics: [WorkTopic] = [
            WorkTopic(id: routine, kind: .schedule, title: "Nightly archive", project: WorkProject(id: "kith", name: "kith"), agents: ["coder"],
                      msgCount: 9, updatedAt: now - 90 * minute),
            WorkTopic(id: agents, kind: .pr, title: "Migrations run once", project: WorkProject(id: "kith", name: "kith"), agents: ["coder", "architect"],
                      ask: .init(text: "Ship tonight or Monday?", entryId: "ag-ask", chat: "coder"), msgCount: 21,
                      stops: [.init(n: 1412, state: "merged"), .init(n: 1418, state: "merged"), .init(n: 1431, state: "open")], updatedAt: now - 4 * minute),
            WorkTopic(id: ask, kind: .thread, title: "Is 0.85 safe for the crop?", project: WorkProject(id: "kith", name: "kith"), agents: ["designer"],
                      msgCount: 2, updatedAt: now - 30 * minute),
            WorkTopic(id: "tt-board", title: "Board waits", project: WorkProject(id: "kith", name: "kith"), agents: ["coder"], msgCount: 5, updatedAt: now - 20 * minute),
            WorkTopic(id: "tt-long", title: "Codex one-shots get their MCP config from the wrong place", project: WorkProject(id: "kith", name: "kith"), agents: ["coder"], // pronoun-ok: about bots, agents or things
                      msgCount: 2, updatedAt: now - 2000 * minute),
            WorkTopic(id: "tt-swap", title: "Swap on the mini", project: WorkProject(id: "kith", name: "kith"), agents: ["coder"], msgCount: 3, updatedAt: now - 50 * minute),
        ]
        store.work.apply(WorkAnswer(sections: [.init(project: WorkProject(id: "kith", name: "kith"), topics: topics)], rev: 1))

        func entry(_ id: String, _ seq: Int64, chat: String, _ kind: String, thread: String? = nil, ago: Int64, topic: String? = nil,
                   aside: Bool = false, data: [String: Any]) -> Entry? {
            var json: [String: Any] = ["id": id, "seq": seq, "botId": chat, "rev": seq, "kind": kind, "turn": seq, "data": data,
                                       "createdAt": now - ago * minute, "updatedAt": now - ago * minute]
            if let thread { json["threadId"] = thread }
            if let topic { json["topicId"] = topic }
            if aside { json["aside"] = true }
            return decode(json)
        }
        func said(_ text: String) -> [String: Any] { ["text": text, "final": true] }
        func asked(_ text: String, _ prompter: [String: Any]) -> [String: Any] { ["text": text, "prompter": prompter] }

        if screen == "mainchat" || screen == "mainchat-top" {
            // The agent's own chat: only Kai's lines, the agent's replies and its telling lines. The rows filed in rooms are
            // in the store too (aside), and none of them shows.
            let id = DemoScreens.chatBotId
            if let coder = bot(id, "Coder", color: "kith:sky", now: now, working: [WorkingLane(chat: id, thread: "m-board")],
                               activity: "Editing BoardView.swift") { store.bots[id] = coder }
            let app: [String: Any] = ["kind": "app"]
            let manager: [String: Any] = ["kind": "manager"]
            let list = [
                // A day back, under a title too long for the divider: the day separator, then the truncated title.
                entry("m0", 0, chat: id, "agent", ago: 2000, topic: "tt-long", data: said("Codex reads its MCP config from the profile, not the repo.")),
                entry("m1", 1, chat: id, "user", ago: 300, data: asked("Why did the nightly archive fail?", app)),
                entry("m2", 2, chat: id, "agent", ago: 298, data: said("The Notion token expired. I renewed it and ran it again.")),
                entry("m3", 3, chat: id, "user", ago: 120, topic: "tt-aside", aside: true, data: asked("Add a test for the sweep", manager)),
                entry("m4", 4, chat: id, "agent", ago: 118, topic: "tt-aside", aside: true, data: said("Test added.")),
                entry("m5", 5, chat: id, "agent", ago: 90, topic: routine, data: said("Nightly archive can't reach Notion. I'll try again at 7.")),
                entry("m-board", 6, chat: id, "user", ago: 60, topic: "tt-board",
                      data: ["text": "Add the waits section to Board", "task": true, "prompter": app,
                             "thread": ["count": 3, "lastAt": now - 20 * minute, "authors": [id], "unread": 0]]),
                entry("m-swap", 7, chat: id, "user", ago: 55, topic: "tt-swap",
                      data: ["text": "Why is swap so high on the mini?", "task": true, "prompter": app,
                             "thread": ["count": 1, "lastAt": now - 50 * minute, "authors": [id], "unread": 0]]),
                entry("m6", 8, chat: id, "agent", thread: "m-board", ago: 58, topic: "tt-board", data: said("On it. I'm reading BoardView first.")),
                entry("m7", 9, chat: id, "agent", thread: "m-swap", ago: 50, topic: "tt-swap",
                      data: said("Chrome is holding 6 GB of compressed pages. Quitting it frees most of the swap.")),
                entry("m8", 10, chat: id, "agent", thread: "m-board", ago: 40, topic: "tt-board", data: said("The waits section is in. Want it above left off?")),
                entry("m9", 11, chat: id, "permission", thread: "m-board", ago: 21, topic: "tt-board", data: [
                    "title": "cargo test -p kith-host", "toolKind": "execute", "status": "pending", "cwd": "/Users/kai/kith",
                    "options": [["optionId": "o1", "name": "Allow once", "kind": "allow_once"], ["optionId": "o3", "name": "Deny", "kind": "reject_once"]],
                ]),
            ].compactMap { $0 }
            // `mainchat-top`: only the oldest rows, so the long title and the day change are on screen without scrolling.
            store.entries[id] = screen == "mainchat-top" ? Array(list.prefix(6)) : list
            store.historyComplete.insert(id)
            return
        }

        // The rooms. The room's chat is "coder" unless an agent says otherwise.
        for (id, name, color) in [("coder", "Coder", "kith:sky"), ("architect", "Architect", "kith:violet"), ("designer", "Designer", "kith:coral")] {
            let lanes = id == "coder" && screen == "topic-agents" ? [WorkingLane(chat: "coder", thread: "ag-root")] : []
            if let b = bot(id, name, color: color, now: now, working: lanes, activity: lanes.isEmpty ? "" : "Running the migration tests") { store.bots[id] = b }
        }
        let manager: [String: Any] = ["kind": "manager"]
        let kai: [String: Any] = ["kind": "app"]
        let schedule: [String: Any] = ["kind": "schedule", "name": "Nightly archive"]
        let architect: [String: Any] = ["kind": "agent", "name": "architect"]

        let brief = "Make the sql migrations run once. Right now every file re-runs on each boot.\n\nKeep a tracking table, a baseline and a lock at boot. "
            + "Split it in two PRs: the table first, then the baseline.\nTell architect if the cutoff is unclear."
        let long = "The baseline has to stop at sql/108. Five files merged since 103, and the tracking table must not claim them.\n" // pronoun-ok: about bots, agents or things
            + "- 104 to 108 are already applied on every Mac\n- 109 onward run through the table\n- the lock is taken before the first file\n"
            + "- a crash mid-file leaves the file unclaimed, so it re-runs next boot\nI would rather keep the table honest than save a retry."
        let routineLong = "Retried twice, backing off 30 seconds.\nBoth times the token returned 401, so the key itself is bad, not the network.\n"
            + "The Notion page for today is created but empty.\nThe notes for the last three days are still waiting in the queue.\nI left the queue as it is."
        let all: [Entry] = [
            // A routine's room: its run, and the one line it told Kai in the main chat.
            entry("rt-n", 1, chat: "coder", "notice", ago: 91, topic: routine, aside: true, data: ["text": "Routine · Nightly archive", "routineId": "r1"]),
            entry("rt-p", 2, chat: "coder", "user", ago: 91, topic: routine, aside: true, data: asked("Archive the day's notes to Notion. Tell me only if something fails.", schedule)),
            entry("rt-1", 3, chat: "coder", "agent", thread: "rt-p", ago: 91, topic: routine, aside: true, data: said("Reading yesterday's notes.")),
            entry("rt-2", 4, chat: "coder", "agent", thread: "rt-p", ago: 91, topic: routine, aside: true, data: said("Pushed 14 notes. The Notion token returned 401.")),
            entry("rt-3", 5, chat: "coder", "agent", thread: "rt-p", ago: 90, topic: routine, aside: true, data: said(routineLong)),
            entry("rt-tell", 6, chat: "coder", "agent", ago: 90, topic: routine, data: said("Nightly archive can't reach Notion. I'll try again at 7.")),
            entry("rt-k", 7, chat: "coder", "user", thread: "rt-p", ago: 40, topic: routine, aside: true, data: asked("Renew the token and run it now.", kai)),
            entry("rt-4", 8, chat: "coder", "agent", thread: "rt-p", ago: 38, topic: routine, aside: true, data: said("Renewed. The archive ran clean: 17 notes in Notion.")),

            // A PR topic: the manager's brief, then coder and architect talking, long replies and a question for Kai.
            entry("ag-b", 20, chat: "coder", "user", ago: 60 * 26, topic: agents, aside: true, data: asked(brief, manager)),
            entry("ag-1", 21, chat: "coder", "agent", thread: "ag-b", ago: 60 * 26 - 1, topic: agents, aside: true, data: said("Reading the boot path first.")),
            entry("ag-2", 22, chat: "coder", "agent", thread: "ag-b", ago: 60 * 26 - 4, topic: agents, aside: true, data: said("The sql files re-run on every boot. Where should the baseline stop?")),
            entry("ag-q", 23, chat: "coder", "user", ago: 60 * 26 - 5, topic: agents, aside: true, data: asked("Where should the baseline stop?", ["kind": "agent", "name": "coder"])),
            entry("ag-3", 24, chat: "architect", "agent", thread: "ag-q", ago: 60 * 25, topic: agents, aside: true, data: said(long)),
            entry("ag-4", 25, chat: "architect", "agent", thread: "ag-q", ago: 60 * 25 - 1, topic: agents, aside: true, data: said("Design is up in the PR description.")),
            entry("ag-5", 26, chat: "coder", "agent", thread: "ag-b", ago: 90, topic: agents, aside: true, data: said("3a is merged. 3b tracks each file once.")),
            entry("ag-6", 27, chat: "coder", "user", ago: 70, topic: agents, aside: true, data: asked("Does 3b hold on the stale lock?", ["kind": "agent", "name": "coder"])),
            entry("ag-7", 28, chat: "architect", "agent", thread: "ag-6", ago: 66, topic: agents, aside: true, data: said("Yes. It takes the lock before the first file and gives it up on exit.")),
            entry("ag-8", 29, chat: "coder", "agent", thread: "ag-b", ago: 30, topic: agents, aside: true, data: said("Fixed. Checks pass and it's on demo.")),
            entry("ag-9", 30, chat: "coder", "agent", thread: "ag-b", ago: 29, topic: agents, aside: true, data: said("Production when you say.")),
            entry("ag-ask", 31, chat: "coder", "permission", thread: "ag-b", ago: 4, topic: agents, aside: true, data: [
                "title": "Ship tonight or Monday?", "toolName": "AskUserQuestion", "status": "pending",
                "options": [["optionId": "o1", "name": "Tonight", "kind": "allow_once"], ["optionId": "o2", "name": "Monday", "kind": "allow_once"]],
            ]),

            // A room of read-only one-shot asks: architect asked designer, nobody else is here.
            entry("as-q", 40, chat: "designer", "user", ago: 31, topic: ask, aside: true, data: asked("Is 0.85 safe for the crop?", architect)),
            entry("as-a", 41, chat: "designer", "agent", thread: "as-q", ago: 30, topic: ask, aside: true, data: said("Safe enough at 0.85. Below 0.8 the hair detail goes.")),
        ].compactMap { $0 }
        for e in all { store.entries[e.botId, default: []].append(e) }
        store.roomHostOverride = Host(all)
        store.roomPageSize = screen == "topic-agents" ? 6 : 60
        for id in ["coder", "architect", "designer"] { store.historyComplete.insert(id) }
    }
}
#endif
