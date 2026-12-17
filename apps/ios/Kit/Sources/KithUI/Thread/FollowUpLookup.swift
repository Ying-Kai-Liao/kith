import KithKit
import Foundation
import Observation

/// What the chat reads of an agent's follow-ups (serve/docs/bot-info.md, "Follow-ups"): which chip sits under which
/// message, what it says, and which follow-up a fired reply answers. Pure, so the states are testable.
struct FollowUpLookup: Equatable {
    /// Follow-ups by the entry whose promise they are tied to, in time order. One with no source entry has no chip.
    private(set) var byEntry: [String: [KithFollowUp]] = [:]
    private(set) var all: [KithFollowUp] = []

    init() {}

    /// `info`: the job rows' live follow-ups and today's ended ones.
    init(info: KithInfo) {
        self.init(followUps: info.schedules.compactMap(\.followUp) + info.followUpsEnded)
    }

    init(followUps: [KithFollowUp]) {
        all = followUps
        for fu in followUps {
            guard let entry = fu.source?.entry else { continue }
            byEntry[entry, default: []].append(fu)
        }
        for key in byEntry.keys { byEntry[key]?.sort { $0.at < $1.at } }
    }

    func chips(for entryId: String) -> [KithFollowUp] { byEntry[entryId] ?? [] }

    /// The follow-up a fired reply answers: by the entry's own mark when it has one, else by the listing's `reply.entry`.
    func answered(by entry: Entry) -> KithFollowUp? {
        if let id = entry.data.followUp?.id, let found = all.first(where: { $0.id == id }) { return found }
        return all.first { $0.reply?.entry == entry.id }
    }

    /// The promise the reply line quotes: the mark's, else the owner's words, else the reason the agent gave.
    static func lineText(_ fu: KithFollowUp, mark: EntryFollowUpMark?) -> String {
        for candidate in [mark?.quote, fu.quote, fu.reason] {
            if let text = candidate?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty { return text }
        }
        return ""
    }

    /// The chip's words: "today 15:00" while coming, then "done 15:00", "not needed" or "cancelled".
    static func chipText(_ fu: KithFollowUp, now: Date = Date(), calendar: Calendar = .current) -> String {
        func clock(_ date: Date) -> String {
            let c = calendar.dateComponents([.hour, .minute], from: date)
            return String(format: "%02d:%02d", c.hour ?? 0, c.minute ?? 0)
        }
        switch fu.state {
        case .fired: return "done \(clock(fu.endedAt ?? fu.at))"
        case .expired: return "not needed"
        case .cancelled: return "cancelled"
        case .coming:
            if calendar.isDate(fu.at, inSameDayAs: now) { return "today \(clock(fu.at))" }
            if let tomorrow = calendar.date(byAdding: .day, value: 1, to: now), calendar.isDate(fu.at, inSameDayAs: tomorrow) {
                return "tomorrow \(clock(fu.at))"
            }
            let c = calendar.dateComponents([.day, .month], from: fu.at)
            let month = calendar.shortMonthSymbols[(c.month ?? 1) - 1]
            return "\(c.day ?? 1) \(month) \(clock(fu.at))"
        }
    }

    enum Tap: Equatable { case menu, reply }

    /// The menu while coming; the reply once done and when it is known; nothing for the rest.
    static func tap(_ fu: KithFollowUp) -> Tap? {
        if fu.state == .coming { return .menu }
        return fu.state == .fired && fu.reply != nil ? .reply : nil
    }
}

/// One answer per agent of what `kithInfo` says about its follow-ups, shared by every row of that chat. Read when a
/// chat shows a row, again after a cancel or when a fired reply shows up that the answer doesn't know yet.
@MainActor @Observable
final class FollowUpDirectory {
    static let shared = FollowUpDirectory()

    private(set) var lookups: [String: FollowUpLookup] = [:]
    private var loadedAt: [String: Date] = [:]
    private var inflight: Set<String> = []
    private var cancelling: Set<String> = []
    /// A read this recent is reused: a chat shows many rows and each asks.
    private let maxAge: TimeInterval = 60

    func lookup(_ botId: String) -> FollowUpLookup { lookups[botId] ?? FollowUpLookup() }

    /// The demo screens have no host to read: the answer is set directly.
    func seed(botId: String, followUps: [KithFollowUp]) {
        lookups[botId] = FollowUpLookup(followUps: followUps)
        loadedAt[botId] = Date()
    }

    func ensure(botId: String, model: BotStore, force: Bool = false) {
        guard model.isOwner, model.bots[botId]?.hqAgent != nil, !inflight.contains(botId) else { return }
        if !force, let at = loadedAt[botId], Date().timeIntervalSince(at) < maxAge { return }
        inflight.insert(botId)
        loadedAt[botId] = Date()
        Task {
            defer { inflight.remove(botId) }
            // An old host or one that can't reach kith leaves the chat as it was: no chips.
            guard let client = try? await model.ready(),
                  let response = try? await client.kithInfo(botId: botId, refresh: force),
                  let info = response.info else { return }
            lookups[botId] = FollowUpLookup(info: info)
        }
    }

    /// Cancel is `kithSchedule` remove on the job; the info it answers with is what every chip then shows. A second
    /// tap while one is on its way sends nothing.
    func cancel(_ fu: KithFollowUp, botId: String, model: BotStore) {
        guard cancelling.insert(fu.id).inserted else { return }
        Task {
            defer { cancelling.remove(fu.id) }
            guard let client = try? await model.ready(),
                  let response = try? await client.kithSchedule(botId: botId, id: fu.jobId, op: "remove"),
                  let info = response.info else { return }
            lookups[botId] = FollowUpLookup(info: info)
            loadedAt[botId] = Date()
        }
    }
}
