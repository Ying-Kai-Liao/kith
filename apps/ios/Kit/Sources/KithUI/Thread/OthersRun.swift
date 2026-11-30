import Foundation
import KithKit

/// A run of an agent's own 1:1 chat that someone or something else prompted, with the agent's replies to it (and its
/// exchanges with other bots). It shows as one line, "Worked with ..."; `items` are the rows it opens to.
struct OthersRunGroup {
    let id: String
    let items: [ChatItem]
    let line: RunLine

    func holds(entry id: String) -> Bool { items.contains { $0.holds(entry: id) } }
}

/// Finds the runs in a 1:1 chat's rows. Pure, so it is tested without a view.
///
/// Who prompted comes from the host (`data.prompter`). Own prompts (`app`, `terminal`) end a run; so does any user
/// entry without a known prompter (an old entry, or one this app does not know), which never folds. A run lasts from
/// an others prompt (`manager`, `schedule`, `agent`, `person`) until the next own prompt, however many prompters
/// came in between (Kith Imported v52: one line, "Worked with a, b +1").
enum OthersRun {
    enum Source: Equatable {
        case own, others, unknown

        init(_ entry: Entry) {
            switch entry.data.prompter?.kind {
            case "app", "terminal": self = .own
            case "manager", "schedule", "agent", "person": self = .others
            default: self = .unknown
            }
        }
    }

    /// An ask or a warning that needs the person: it stays out of the fold and shows under the fold line, so the run
    /// never hides what needs them (a pending permission or key card, an unanswered question, an error, a failed reply).
    static func isAsk(_ entry: Entry) -> Bool {
        switch entry.kind {
        case "permission": return entry.data.status == "pending"
        case "agent": return entry.data.unanswered == true || ["failed", "error"].contains(entry.data.status ?? "")
        case "notice": return entry.data.style == "error"
        default: return false
        }
    }

    /// `items` with each run folded to one item. `working`: the agent is working now, so a run that ends the chat is live.
    /// Replies to the run and answered asks fold in; asks that need the person stay under its line. `botId` is the chat's
    /// agent, the face on a line until a reply names another.
    static func fold(_ items: [ChatItem], working: Bool, botId: String? = nil, names: PromptNames = PromptNames()) -> [ChatItem] {
        var out: [ChatItem] = []
        var run: Builder?
        var held: [ChatItem] = []
        // The replies now being written answer someone else (false: they answer the person).
        var others = false

        func close(live: Bool = false) {
            if let built = run {
                out.append(built.item(live: live))
                out += built.asks
            }
            // A time separator that came inside the run belongs after it, unless the run went on.
            out += held
            run = nil
            held = []
        }

        for item in items {
            switch item.kind {
            case .separator:
                if run != nil { held.append(item) } else { out.append(item) }
            case let .entry(entry, _):
                if entry.kind == "user" {
                    switch Source(entry) {
                    case .others:
                        others = true
                        held = []
                        if run == nil { run = Builder(firstId: item.id, botId: botId) }
                        run?.prompt(item, who: names.label(entry.data.prompter))
                    case .own, .unknown:
                        others = false
                        close()
                        out.append(item)
                    }
                } else if run != nil, others {
                    held = []
                    if isAsk(entry) { run?.asks.append(item) } else { run?.add(item, entry: entry) }
                } else {
                    // A run that only holds bot exchanges ends at the first thing the person's own conversation brings.
                    close()
                    out.append(item)
                }
            case let .exchanges(group):
                // A bot-to-bot exchange joins the run; it does not change who the next reply answers.
                held = []
                if run == nil { run = Builder(firstId: item.id, botId: botId) }
                run?.exchange(item, group: group, peer: names.peer(group.peerId))
            case .topic, .task, .othersRun, .subject:
                others = false
                close()
                out.append(item)
            }
        }
        // A reply still being written keeps the run going.
        let streaming = run?.items.contains { item in
            if case let .entry(e, _) = item.kind { return e.data.status == "streaming" }
            return false
        } ?? false
        close(live: working || streaming)
        return out
    }

    private struct Builder {
        let firstId: String
        var items: [ChatItem] = []
        var asks: [ChatItem] = []
        var line = RunLine()

        init(firstId: String, botId: String?) {
            self.firstId = firstId
            line.botId = botId
        }

        mutating func prompt(_ item: ChatItem, who: String) {
            items.append(item)
            if !line.who.contains(who) { line.who.append(who) }
        }

        mutating func exchange(_ item: ChatItem, group: BotExchangeGroup, peer: String) {
            items.append(item)
            line.replies += group.count
            if !line.who.contains(peer) { line.who.append(peer) }
            line.botId = group.peerId
        }

        mutating func add(_ item: ChatItem, entry: Entry) {
            items.append(item)
            if entry.kind == "agent" {
                line.replies += 1
                if let author = entry.data.author { line.botId = author }
            }
            if let title = entry.data.topic?.title, !title.isEmpty, !line.topics.contains(title) { line.topics.append(title) }
        }

        func item(live: Bool) -> ChatItem {
            var line = line
            line.live = live
            // The first message names the run, so new entries arriving into it keep its row.
            let id = "run-\(firstId)"
            return ChatItem(id: id, kind: .othersRun(OthersRunGroup(id: id, items: items, line: line)))
        }
    }
}
