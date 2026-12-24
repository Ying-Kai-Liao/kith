import Foundation
import KithKit
import SwiftUI

/// "Catch me up" in a group room (designer group-catch-up): with ten or more new main-chat messages since the reader's
/// last visit, one line under the newest message offers a short summary written for them alone. The host stores and
/// posts nothing (`catchUp`), so what is written lives in `CatchUpSession` until the room is left.
enum CatchUpLogic {
    /// New main-chat messages it takes before the line shows.
    static let threshold = 10
    /// What one history page holds: a chat that has not loaded back to the read point may have more than it shows.
    static let historyWindow = 100

    /// The kinds the host counts (user messages and final agent lines, main chat only; a thread's root is main chat).
    static func counts(_ entry: Entry) -> Bool {
        entry.threadId == nil && entry.aside != true && (entry.kind == "user" || (entry.kind == "agent" && entry.data.final == true))
    }

    struct Offer: Equatable {
        var count: Int
        /// The loaded history does not reach the read point: the real count is at least `count`.
        var plus: Bool
        var after: Int64
        var label: String { CatchUpLogic.label(count: count, plus: plus) }
    }

    /// "23 new messages", "100+ new messages".
    static func label(count: Int, plus: Bool) -> String { "\(plus ? "\(historyWindow)+" : "\(count)") new messages" }
    static func writingLine(count: Int, plus: Bool) -> String { "Catching up on \(plus ? "\(historyWindow)+" : "\(count)") messages\u{2026}" }
    static func ruleLabel(total: Int64) -> String { "Catch-up \u{00B7} \(total) messages" }

    /// The offer for entries newer than `point`; nil without a stored point (a first visit, a new stay, a new device)
    /// and below the threshold.
    static func offer(entries: [Entry], point: Int64?, canLoadOlder: Bool) -> Offer? {
        guard let point else { return nil }
        let count = entries.filter { $0.seq > point && $0.seq != Int64.max && counts($0) }.count
        let reaches = entries.contains { $0.seq > 0 && $0.seq <= point }
        return count >= threshold ? Offer(count: count, plus: canLoadOlder && !reaches, after: point) : nil
    }

    /// The newest seq this device has loaded: where the next visit counts from.
    static func newestSeq(_ entries: [Entry]) -> Int64? {
        entries.map(\.seq).filter { $0 > 0 && $0 != Int64.max }.max()
    }

    /// One point per room and per stay: a person removed and added back starts a new stay and gets no offer for the gap.
    static func key(room: String, stay: Int64?) -> String { "catchUp.read.\(room).\(stay.map(String.init) ?? "owner")" }

    static let usageLimit = "Over your usage limit."

    /// The host's plain refusal for the limit; everything else (no agent in the room, a dropped link) is one line.
    static func failure(_ error: Error) -> String {
        error.localizedDescription == usageLimit ? usageLimit : "Couldn\u{2019}t catch up."
    }
}

/// One open room's catch-up: the read point it counts from, and the offer's state. Dropped when the room is left.
@MainActor @Observable final class CatchUpSession {
    enum Phase: Equatable {
        case idle
        case writing(count: Int, plus: Bool)
        case done(text: String, total: Int64)
        case failed(String)
        /// The host had nothing to write: the offer goes.
        case dropped
    }

    private(set) var phase: Phase = .idle
    /// What the last tap asked, for Try again.
    private(set) var request: CatchUpLogic.Offer?
    private var key: String?
    private var point: Int64?
    /// Counts room changes (a new stay, leaving): a call started before one has its answer dropped.
    private var generation = 0
    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) { self.defaults = defaults }

    /// The point read for `key`; a different key (another stay) starts clean.
    func load(key: String) {
        if self.key != key { generation += 1; phase = .idle; request = nil }
        self.key = key
        point = defaults.object(forKey: key) as? Int64
    }

    func point(forKey key: String) -> Int64? { self.key == key ? point : nil }

    /// Remembers what this device showed, for the next visit. Never moves back.
    func save(key: String, newest: Int64?) {
        guard let newest, newest > (defaults.object(forKey: key) as? Int64 ?? 0) else { return }
        defaults.set(newest, forKey: key)
    }

    func leave() {
        generation += 1
        phase = .idle
        request = nil
        key = nil
        point = nil
    }

    var busy: Bool { if case .writing = phase { true } else { false } }

    /// One call at a time: a second tap while it runs does nothing.
    func start(_ offer: CatchUpLogic.Offer, call: @escaping @MainActor (Int64) async throws -> HostContract.CatchUp) {
        guard !busy else { return }
        phase = .writing(count: offer.count, plus: offer.plus)
        request = offer
        let mine = generation
        Task {
            let next: Phase
            do {
                let answer = try await call(offer.after)
                next = answer.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .dropped : .done(text: answer.text, total: answer.total)
            } catch {
                next = .failed(CatchUpLogic.failure(error))
            }
            guard mine == generation else { return }
            phase = next
        }
    }
}

/// The line under the newest message: the offer, the writing, the summary or the failure, all in the same place.
struct CatchUpLine: View {
    let botId: String
    let offer: CatchUpLogic.Offer?
    let session: CatchUpSession
    @Environment(BotStore.self) private var model

    var body: some View {
        Group {
            switch session.phase {
            case .idle:
                if let offer {
                    HStack(spacing: 10) {
                        Text(offer.label).kithText(.secondary).foregroundStyle(Palette.muted)
                        pill("Catch me up") { run(offer) }
                        Spacer(minLength: 0)
                    }
                }
            case let .writing(count, plus):
                HStack(spacing: 10) {
                    Spinner(size: 14)
                    Text(CatchUpLogic.writingLine(count: count, plus: plus)).kithText(.secondary).foregroundStyle(Palette.muted)
                    Spacer(minLength: 0)
                }
                .frame(minHeight: 44)
                .accessibilityElement(children: .combine)
            case let .done(text, total):
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        Rectangle().fill(Palette.border).frame(height: 1)
                        Text(CatchUpLogic.ruleLabel(total: total)).font(.system(size: 12)).foregroundStyle(Palette.muted).fixedSize()
                        Rectangle().fill(Palette.border).frame(height: 1)
                    }
                    Text(text).kithText(.body).foregroundStyle(Palette.ink).frame(maxWidth: .infinity, alignment: .leading)
                    Text("Only you see this").font(.system(size: 12)).foregroundStyle(Palette.muted)
                }
                .padding(.top, 8)
            case let .failed(message):
                HStack(spacing: 10) {
                    Text(message).kithText(.secondary).foregroundStyle(Palette.muted)
                    if let request = session.request {
                        pill("Try again") { run(request) }
                    }
                    Spacer(minLength: 0)
                }
            case .dropped:
                EmptyView()
            }
        }
        .padding(.top, 14)
        .padding(.bottom, 4)
    }

    /// 44 pt to tap, drawn 36 pt tall as in the design.
    private func pill(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: 14, weight: .semibold)).foregroundStyle(Palette.ink)
                .padding(.horizontal, 14).frame(minHeight: 36)
                .overlay(Capsule().strokeBorder(Palette.border, lineWidth: 1))
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(session.busy)
    }

    private func run(_ offer: CatchUpLogic.Offer) {
        session.start(offer) { [botId, model] after in
            try await model.withLink { try await $0.catchUp(botId: botId, after: after) }
        }
    }
}

/// Keeps the read point: counted from on opening and on return to the app, saved on leaving it.
private struct CatchUpLifecycle: ViewModifier {
    let botId: String
    let session: CatchUpSession
    @Environment(BotStore.self) private var model
    @Environment(\.scenePhase) private var scenePhase

    private var key: String { CatchUpLogic.key(room: botId, stay: model.myRooms[botId]?.stay) }
    private var isRoom: Bool { model.bots[botId]?.isGroup == true }

    func body(content: Content) -> some View {
        content
            .onAppear { if isRoom { session.load(key: key) } }
            .onDisappear {
                if isRoom { session.save(key: key, newest: CatchUpLogic.newestSeq(model.allEntries(botId))) }
                session.leave()
            }
            .onChange(of: key) { _, new in if isRoom { session.load(key: new) } }
            .onChange(of: scenePhase) { _, phase in
                guard isRoom else { return }
                if phase == .active {
                    session.load(key: key)
                } else {
                    session.save(key: key, newest: CatchUpLogic.newestSeq(model.allEntries(botId)))
                }
            }
    }
}

extension View {
    func catchUpLifecycle(botId: String, session: CatchUpSession) -> some View { modifier(CatchUpLifecycle(botId: botId, session: session)) }
}
