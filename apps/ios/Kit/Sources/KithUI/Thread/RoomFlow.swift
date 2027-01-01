import Foundation
import KithKit

// What a topic room is made of (designer 12-01, topics/index.html and agent-conversations): nothing folded. Agents
// talking to each other read as a conversation, a manager's brief is a PromptLine, consecutive replies of one agent sit
// under one face and name. Pure, so each rule is tested without a view.

/// One reply of an agent in a room. A long one carries a short summary; the line count is for "more · N lines".
struct RoomAgentLine: Identifiable, Equatable {
    let id: String
    let text: String
    let summary: String?
    let lines: Int
}

/// Consecutive replies of one agent to the same party: one face and name, the time on the first only.
struct RoomAgentRun: Identifiable, Equatable {
    /// The first reply's id: it names the run, so replies arriving into it keep its row.
    let id: String
    /// The bot id of the agent that spoke.
    let agent: String
    /// Who it is answering or telling, as a name; nil when it answers Kai (no tag needed).
    let to: String?
    let time: Date
    var lines: [RoomAgentLine]
}

enum RoomRow: Identifiable, Equatable {
    case day(Date)
    /// Someone or something else started this (a manager's brief, a schedule, an agent): who, and the full text.
    case prompt(id: String, who: String, text: String, date: Date)
    /// A message drawn as in a chat: Kai's own, or another person's.
    case user(Entry)
    case agent(RoomAgentRun)
    /// A question that waits on Kai, or its answered line.
    case card(Entry)

    var id: String {
        switch self {
        case let .day(date): "day-\(Int(date.timeIntervalSince1970))"
        case let .prompt(id, _, _, _): id
        case let .user(entry), let .card(entry): entry.id
        case let .agent(run): "run-\(run.id)"
        }
    }

    /// Whether this row shows the entry (a message a search or an ask points at).
    func holds(entry id: String) -> Bool {
        switch self {
        case let .prompt(rowId, _, _, _): rowId == id
        case let .user(entry), let .card(entry): entry.id == id
        case let .agent(run): run.lines.contains { $0.id == id }
        case .day: false
        }
    }
}

/// Names a room needs: an agent by its bot id, and a prompter.
struct RoomNames {
    var agent: (String) -> String = { $0 }
    var prompters = PromptNames()
    /// The other person who posted an entry (`BotStore.postingPerson`).
    var person: (Entry) -> PostingPerson? = { $0.postingPerson(invitee: false, owner: "", known: { _ in nil }) }

    /// Who started a prompt, for its line: a routine by its job name.
    func who(_ prompter: EntryPrompter?) -> String {
        if prompter?.kind == "schedule", let job = prompter?.name, !job.isEmpty { return job }
        return prompters.label(prompter)
    }

    /// A short name for who a prompt came from, for the `→ @to` of the replies to it.
    func to(_ prompter: EntryPrompter?) -> String? {
        guard let prompter else { return nil }
        switch prompter.kind {
        case "agent": return prompter.name.flatMap { $0.isEmpty ? nil : agent($0) } ?? "agent"
        case "manager": return "manager"
        // A routine is not someone to answer to: its run just speaks.
        case "schedule": return nil
        // Its `name` is an id: unknown, the reply carries no tag.
        case "person": return prompters.resolve(prompter)
        default: return nil
        }
    }
}

enum RoomFlow {
    /// The room's rows from the topic's entries (any order, any agents, any threads).
    static func rows(_ entries: [Entry], names: RoomNames = RoomNames(), calendar: Calendar = .current) -> [RoomRow] {
        var seen = Set<String>()
        let ordered = entries
            .filter { !WakeUp.isWake($0) && seen.insert($0.id).inserted }
            .sorted { ($0.createdAt, $0.seq) < ($1.createdAt, $1.seq) }
        var out: [RoomRow] = []
        // Whom a thread's agent replies answer, by the thread's root.
        var answering: [String: String?] = [:]
        var lastDay: Date?

        func day(_ date: Date) {
            let start = calendar.startOfDay(for: date)
            guard lastDay != start else { return }
            lastDay = start
            out.append(.day(start))
        }

        func say(agent: String, to: String?, line: RoomAgentLine, at date: Date) {
            if case let .agent(run)? = out.last, run.agent == agent, run.to == to, calendar.isDate(run.time, inSameDayAs: date) {
                var run = run
                run.lines.append(line)
                out[out.count - 1] = .agent(run)
            } else {
                day(date)
                out.append(.agent(RoomAgentRun(id: line.id, agent: agent, to: to, time: date, lines: [line])))
            }
        }

        func line(_ id: String, _ text: String) -> RoomAgentLine {
            let folded = OwnGist.folded(text)
            return RoomAgentLine(id: id, text: text, summary: folded?.gist, lines: folded?.lines ?? OwnGist.lines(text))
        }

        for e in ordered {
            switch e.kind {
            case "user":
                guard e.isChat else { continue }
                let key = e.threadId ?? e.id
                if let person = names.person(e) {
                    answering[key] = person.name
                    day(e.date)
                    out.append(.user(e))
                } else if e.promptSource() == .others {
                    let prompter = e.resolvedPrompter()
                    answering[key] = names.to(prompter)
                    day(e.date)
                    out.append(.prompt(id: e.id, who: names.who(prompter), text: e.data.text ?? "", date: e.date))
                } else {
                    answering[key] = .some(nil)
                    day(e.date)
                    out.append(.user(e))
                }
            case "agent":
                guard e.isChat, let text = e.data.text, !text.isEmpty, e.data.unanswered != true else { continue }
                let to = e.threadId.flatMap { answering[$0] ?? nil }
                say(agent: e.data.author ?? e.botId, to: to, line: line(e.id, text), at: e.date)
            case "permission":
                day(e.date)
                out.append(.card(e))
            case "notice":
                // Agents talking through the team tool: the sender says it to the other, who answers.
                guard let m = e.data.botMessage else { continue }
                say(agent: m.sourceBotId, to: names.agent(m.targetBotId), line: line(e.id, m.text), at: e.date)
                if let reply = m.reply, !reply.isEmpty {
                    say(agent: m.targetBotId, to: names.agent(m.sourceBotId), line: line("\(e.id)-reply", reply), at: e.date)
                }
            default:
                continue
            }
        }
        return out
    }

    /// Whether a message row shows its face and name: not when it follows one of the same person.
    static func groupStart(_ entry: Entry, after previous: RoomRow?, invitee: Bool = false, people: Bool = false) -> Bool {
        guard case let .user(before)? = previous else { return true }
        if ChatRuns.lapsed(author: ThreadFeed.authorKey(entry, invitee: invitee), previous: before.date, at: entry.date, people: people) { return true }
        return ThreadFeed.groupKey(before, invitee: invitee) != ThreadFeed.authorKey(entry, invitee: invitee)
    }
}
