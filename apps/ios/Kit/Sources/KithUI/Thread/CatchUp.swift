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
    /// The messages the summary was written from; the host's total when it reports none used.
    static func ruleLabel(used: Int64, total: Int64) -> String { "Catch-up \u{00B7} \(used > 0 ? used : total) messages" }

    /// The offer for entries after `point` up to `ceiling`, the newest the room had when it opened: what arrives while
    /// the reader watches never creates or grows it. Nil without a stored point (a first visit, a new stay, a new
    /// device), before the ceiling is known and below the threshold.
    static func offer(entries: [Entry], point: Int64?, ceiling: Int64?, canLoadOlder: Bool) -> Offer? {
        guard let point, let ceiling else { return nil }
        let count = entries.filter { $0.seq > point && $0.seq <= ceiling && counts($0) }.count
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
        case done(text: String, used: Int64, total: Int64)
        case failed(String)
        /// The host had nothing to write: the offer goes.
        case dropped
    }

    private(set) var phase: Phase = .idle
    /// What the last tap asked, for Try again.
    private(set) var request: CatchUpLogic.Offer?
    /// The call in flight (or the last one): tests await it instead of sleeping for it.
    private(set) var running: Task<Void, Never>?
    private var key: String?
    private var point: Int64?
    /// The newest seq the host had when the room opened (or came back to the foreground, or changed stay); nil until then.
    private(set) var ceiling: Int64?
    /// Counts room changes (a new stay, leaving): a call started before one has its answer dropped.
    private var generation = 0
    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        #if DEBUG
        if let demo = DemoScreens.catchUpPhase { phase = demo.phase; request = demo.request }
        #endif
    }

    /// The point read for `key`; a different key (another stay) starts clean. `current`: `newest` is the host's, not the
    /// cache's. A ceiling from the cache would shut out what came while the reader was away, so it waits for `settle`.
    func load(key: String, newest: Int64?, current: Bool) {
        if let old = self.key, old != key { generation += 1; phase = .idle; request = nil }
        self.key = key
        point = defaults.object(forKey: key) as? Int64
        ceiling = current ? newest : nil
    }

    /// The room was read from the host after it opened: the first read sets the ceiling.
    func settle(newest: Int64?) {
        if ceiling == nil { ceiling = newest }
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
        ceiling = nil
    }

    var busy: Bool { if case .writing = phase { true } else { false } }

    /// One call at a time: a second tap while it runs does nothing.
    func start(_ offer: CatchUpLogic.Offer, call: @escaping @MainActor (Int64) async throws -> HostContract.CatchUp) {
        guard !busy else { return }
        phase = .writing(count: offer.count, plus: offer.plus)
        request = offer
        let mine = generation
        running = Task {
            let next: Phase
            do {
                let answer = try await call(offer.after)
                next = answer.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .dropped : .done(text: answer.text, used: answer.used, total: answer.total)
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
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Group {
            switch session.phase {
            case .idle:
                if let offer {
                    lineWithButton(offer.label, "Catch me up") { run(offer) }
                }
            case let .writing(count, plus):
                HStack(spacing: 10) {
                    Spinner(size: 14)
                    Text(CatchUpLogic.writingLine(count: count, plus: plus)).kithText(.secondary).foregroundStyle(Palette.muted)
                    Spacer(minLength: 0)
                }
                .frame(minHeight: 44)
                .accessibilityElement(children: .combine)
            case let .done(text, used, total):
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        Rectangle().fill(Palette.border).frame(height: 1)
                        Text(CatchUpLogic.ruleLabel(used: used, total: total)).font(.system(size: 12)).foregroundStyle(Palette.muted).fixedSize()
                        Rectangle().fill(Palette.border).frame(height: 1)
                    }
                    Text(text).kithText(.body).foregroundStyle(Palette.ink).frame(maxWidth: .infinity, alignment: .leading)
                    Text("Only you see this").font(.system(size: 12)).foregroundStyle(Palette.muted)
                }
                .padding(.top, 8)
            case let .failed(message):
                lineWithButton(message, session.request == nil ? nil : "Try again") { if let request = session.request { run(request) } }
            case .dropped:
                EmptyView()
            }
        }
        .padding(.top, 14)
        .padding(.bottom, 4)
        #if DEBUG
        .dynamicTypeSize(DemoScreens.catchUpXXL ? .accessibility1 : typeSize)
        #endif
    }

    /// The text and its button side by side; at a large type size the button drops under the text.
    private func lineWithButton(_ text: String, _ button: String?, action: @escaping () -> Void) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                Text(text).kithText(.secondary).foregroundStyle(Palette.muted)
                if let button { pill(button, action: action) }
                Spacer(minLength: 0)
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(text).kithText(.secondary).foregroundStyle(Palette.muted).padding(.vertical, 4)
                if let button { pill(button, action: action) }
            }
        }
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
    private var newest: Int64? { CatchUpLogic.newestSeq(model.allEntries(botId)) }
    private var isRoom: Bool { model.bots[botId]?.isGroup == true }
    private func load(_ key: String) { session.load(key: key, newest: newest, current: model.isCurrent(botId)) }

    func body(content: Content) -> some View {
        content
            .onAppear { if isRoom { load(key) } }
            .onDisappear {
                if isRoom { session.save(key: key, newest: CatchUpLogic.newestSeq(model.allEntries(botId))) }
                session.leave()
            }
            .onChange(of: key) { _, new in if isRoom { load(new) } }
            .onChange(of: model.isCurrent(botId)) { _, now in if isRoom, now { session.settle(newest: newest) } }
            .onChange(of: model.roomReads[botId]) { _, _ in if isRoom { session.settle(newest: newest) } }
            .onChange(of: scenePhase) { _, phase in
                guard isRoom else { return }
                if phase == .active {
                    load(key)
                } else {
                    session.save(key: key, newest: CatchUpLogic.newestSeq(model.allEntries(botId)))
                }
            }
    }
}

extension View {
    func catchUpLifecycle(botId: String, session: CatchUpSession) -> some View { modifier(CatchUpLifecycle(botId: botId, session: session)) }
}
