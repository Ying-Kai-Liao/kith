import KithKit
import SwiftUI

/// Pure mapping from the store's entries onto the redesign's components: the thread chip and the order
/// of an open thread. No views here, so it is tested.
enum ThreadFeed {
    // MARK: place

    static func place(_ folder: PlaceFolder?) -> ThreadChipModel.Place? {
        guard let folder, !folder.name.isEmpty else { return nil }
        return folder.kind == "project" ? .project(folder.name) : .folder(folder.name)
    }

    // MARK: chip

    /// What hangs under a task's first message. `yourTurn`: a question waits for the reader.
    static func chip(face: CrewFace, tint: AgentTint, count: Int, unread: Int?, lastAt: Int64, place: PlaceFolder?,
                     yourTurn: Bool, summary: ThreadSummary? = nil, mac: String? = nil, now: Date = .now) -> ThreadChipModel {
        ThreadChipModel(face: face, replies: count, newReplies: max(0, unread ?? 0),
                        time: RelativeTime.day(Date(milliseconds: lastAt), now: now), place: self.place(place),
                        yourTurn: yourTurn, tint: tint, origin: origin(summary), originLabel: summary?.runLabel, writer: writerChip(summary, mac: mac))
    }

    // MARK: terminal threads (continue anywhere)

    /// The origin tag for a thread started outside the app; nil for the app, a bot, or a word we don't know.
    static func origin(_ summary: ThreadSummary?) -> OriginTag.Origin? {
        switch summary?.threadOrigin {
        case .terminal: .terminal
        case .discord: .discord
        case .telegram: .telegram
        case .slack: .slack
        default: nil
        }
    }

    /// The chip while somebody else holds the thread: "In terminal · Mac mini", or working.
    static func writerChip(_ summary: ThreadSummary?, mac: String?) -> StatusChip.Kind? {
        guard let summary, summary.isHeldElsewhere else { return nil }
        return .writer(working: summary.liveBusy == true, mac: mac)
    }

    /// What the dock's place shows for a held thread; nil when the app may write.
    /// `unreachable`: the computer is offline, so what the terminal is doing is unknown.
    static func writerPhase(_ summary: ThreadSummary?, taking: Bool, failed: Bool, unreachable: Bool) -> WriterPhase? {
        guard let summary, summary.isHeldElsewhere else { return nil }
        if taking { return .taking }
        if unreachable { return .unreachable }
        if failed { return .failed }
        return summary.liveBusy == true ? .working : .idle
    }

    /// The divider words of a writer-change notice; nil for any other notice (including a change we don't know).
    static func writerDivider(_ entry: Entry, mac: String) -> WriterDivider.Kind? {
        switch entry.data.writerChangeKind {
        case .startedInTerminal: .startedInTerminal(mac: mac)
        case .openedInTerminal: .openedInTerminal(mac: mac)
        case .tookOver: .tookOver
        case .terminalClosed: .terminalClosed
        case .other, nil: nil
        }
    }

    // MARK: rooms

    /// Who wrote an entry, for grouping a run of messages under one name: an outside bot's post is its own author,
    /// not the owner's (the host stores it as a user entry), and so is each person's in a room.
    /// `invitee`: the reader is a person in somebody else's room, where the nonce marks their own message (pending or
    /// confirmed) and an entry with neither nonce nor sender is the owner's. The owner's chats never read either.
    static func authorKey(_ e: Entry, invitee: Bool = false) -> String {
        if invitee, e.kind == "user", !e.isRoomBotPost {
            if e.data.clientNonce != nil { return "user" }
            if e.data.sender == nil { return "person:owner" }
        }
        if e.isRoomBotPost { return "bot:\(e.data.roomBot?.botId ?? "")" }
        if e.kind == "user", let person = e.data.sender?.personKey { return "person:\(person)" }
        if e.promptSource() == .others { return "prompt:\(e.resolvedPrompter()?.name ?? e.resolvedPrompter()?.kind ?? "")" }
        return e.kind == "user" ? "user" : e.kind == "agent" ? "agent:\(e.data.author ?? "")" : e.kind
    }

    /// What the next entry is grouped against; nil when `e` shows no name the next one could sit under.
    static func groupKey(_ e: Entry, invitee: Bool = false) -> String? {
        guard e.kind == "user" || e.kind == "agent", !RoomUnsend.isUnsent(e) else { return nil }
        return authorKey(e, invitee: invitee)
    }

    /// Where each ended run's closing line goes: after the last reply of that run that was not late (a late reply
    /// comes after the stop line), or after the message that opened it when nobody answered. Runs whose place isn't in
    /// the loaded chat get none.
    static func endLines(_ items: [ChatItem], conversations: [RoomConversation]) -> [String: [RoomConversation]] {
        var out: [String: [RoomConversation]] = [:]
        for run in conversations where run.endLine != nil {
            let replied = items.last { item in
                guard case let .entry(e, _) = item.kind else { return false }
                return e.data.conversation == run.conversation && !e.data.isLate
            }
            let anchor = replied ?? run.opening.flatMap { opening in items.first { $0.holds(entry: opening) } }
            if let anchor { out[anchor.id, default: []].append(run) }
        }
        return out
    }

    // MARK: open thread

    /// What an open thread shows under its first message, in order.
    enum Reply: Identifiable, Equatable {
        case entry(Entry, groupStart: Bool)
        /// A gap of more than an hour (thread screen only).
        case separator(Date, id: String)

        var id: String {
            switch self {
            case .entry(let e, _): ThreadFeed.stableId(e)
            case .separator(_, let id): id
            }
        }
    }

    /// Your own message keeps its `user-<nonce>` id when the server confirms it, so the row doesn't redraw or jump
    /// (the same rule as `ChatItem.build`).
    static func stableId(_ e: Entry) -> String {
        if e.kind == "user", let nonce = e.data.clientNonce, !nonce.isEmpty { return "user-\(nonce)" }
        return e.id
    }

    /// Chat-visible replies. Tool calls, thinking and plans never show.
    static func replies(_ entries: [Entry], separators: Bool = false, invitee: Bool = false) -> [Reply] {
        var lastDate: Date?
        var out: [Reply] = []
        var lastAuthor: String?
        for e in entries {
            // Tool entries are not chat: the thread never shows an agent's working steps.
            guard e.isChat else { continue }
            if separators {
                if lastDate.map({ e.date.timeIntervalSince($0) > 3600 }) ?? true {
                    out.append(.separator(e.date, id: "sep-\(stableId(e))"))
                    lastAuthor = nil
                }
                lastDate = e.date
            }
            let author = authorKey(e, invitee: invitee)
            out.append(.entry(e, groupStart: author != lastAuthor))
            lastAuthor = groupKey(e, invitee: invitee)
        }
        return out
    }

    /// Fewer replies are loaded than the host's summary counts. The summary counts a thread's user messages and final
    /// agent replies only, so loaded tool rows, thoughts and cards must not count toward it. No summary: nothing to compare.
    static func isMissingReplies(_ replies: [Entry], summary: ThreadSummary?) -> Bool {
        guard let total = summary?.count else { return false }
        return replies.filter { $0.kind == "user" || ($0.kind == "agent" && $0.data.final == true) }.count < total
    }

    /// A question waits on the reader: a permission card still pending. In a thread another writer holds it is
    /// theirs to answer, not the reader's.
    static func hasQuestion(_ replies: [Entry], held: Bool = false) -> Bool {
        !held && replies.contains { $0.kind == "permission" && $0.data.status == "pending" }
    }
}
