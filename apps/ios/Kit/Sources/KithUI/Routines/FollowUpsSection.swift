import KithKit
import Observation
import SwiftUI

/// Cancels waiting out their Undo: nothing is sent until the time is up. A second Cancel on the same follow-up while it
/// waits (or after it was sent) starts nothing; Undo and then Cancel again starts a fresh wait. The view that made it
/// going away does not stop a cancel already started: the person meant it.
@MainActor @Observable
final class FollowUpCancels {
    private(set) var waiting: Set<String> = []
    @ObservationIgnored private var tasks: [String: Task<Void, Never>] = [:]
    @ObservationIgnored private var sent: Set<String> = []
    @ObservationIgnored let delay: Duration
    /// How the Undo time passes: the real clock in the app, a gate the test opens by hand.
    @ObservationIgnored let sleep: @Sendable (Duration) async -> Void
    @ObservationIgnored private var started: [Task<Void, Never>] = []
    /// Asks the host to remove the job; false when it refused, which lets the row be cancelled again.
    @ObservationIgnored var send: @MainActor (KithFollowUp) async -> Bool

    init(delay: Duration = .seconds(5), sleep: @escaping @Sendable (Duration) async -> Void = { try? await Task.sleep(for: $0) }, send: @escaping @MainActor (KithFollowUp) async -> Bool = { _ in true }) {
        self.delay = delay
        self.sleep = sleep
        self.send = send
    }

    func start(_ followUp: KithFollowUp) {
        guard !waiting.contains(followUp.id), !sent.contains(followUp.id) else { return }
        waiting.insert(followUp.id)
        let task = Task { [delay, sleep] in
            await sleep(delay)
            guard !Task.isCancelled else { return }
            await fire(followUp)
        }
        tasks[followUp.id] = task
        started.append(task)
    }

    /// Waits for every started wait to end (a test, after it lets the time pass).
    func settle() async {
        for task in started { await task.value }
        started = []
    }

    func undo(_ id: String) {
        tasks[id]?.cancel()
        tasks[id] = nil
        waiting.remove(id)
    }

    private func fire(_ followUp: KithFollowUp) async {
        tasks[followUp.id] = nil
        sent.insert(followUp.id)
        // The row stays struck through until the list is read again.
        let ok = await send(followUp)
        waiting.remove(followUp.id)
        if !ok { sent.remove(followUp.id) }
    }
}

/// Routines › Follow-ups: what agents set for themselves (or were asked to), with who, why and when, and a way to cancel.
/// One section of `PageRow`s; hidden when nothing is coming and nothing ended today. The same rows show on an agent's page,
/// filtered to that agent (`KithFollowUps.group(..., botId:)`).
///
/// Mounted where Routines are listed today; you-subpages' P3 moves the mount.
public struct FollowUpsSection: View {
    let followUps: KithFollowUps
    let store: BotStore
    /// The agent whose page this is: the bot a follow-up with no bot id of its own belongs to.
    var botId: String?
    /// The host's answer to a cancel (the agent's info read back): the caller shows it or reads the list again.
    let changed: (KithInfoResponse) async -> Void

    @Environment(AccountStore.self) private var accounts: AccountStore?
    @Environment(\.dismissModal) private var dismiss
    @State private var cancels = FollowUpCancels()
    @State private var error: String?

    public init(followUps: KithFollowUps, store: BotStore, botId: String? = nil, changed: @escaping (KithInfoResponse) async -> Void) {
        self.followUps = followUps
        self.store = store
        self.botId = botId
        self.changed = changed
    }

    public var body: some View {
        if !followUps.isEmpty {
            PageSection("Follow-ups", accessory: {
                if !followUps.coming.isEmpty { PageSectionCount(text: "\(followUps.coming.count) coming") }
            }) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(followUps.coming) { row($0) }
                    if !followUps.earlier.isEmpty {
                        PageEmptyLine("Earlier today").padding(.vertical, 8)
                        ForEach(followUps.earlier) { row($0) }
                    }
                    if let error { PageEmptyLine(error).foregroundStyle(Palette.danger).padding(.top, 6) }
                    PageFooter(KithFollowUp.footer).padding(.top, 8)
                }
            }
            .onAppear { cancels.send = { await remove($0) } }
        }
    }

    private func row(_ f: KithFollowUp) -> some View {
        let cancelling = cancels.waiting.contains(f.id)
        let ended = f.isEnded
        let canCancel = !ended && !cancelling && !store.isOffline
        let opens: (() -> Void)? = f.source == nil ? nil : { open(f) }
        return PageRow(title: f.reason, subtitle: cancelling ? "Cancelled by you \(KithFollowUp.clock(.now))" : f.stateLine(),
                       struck: cancelling || f.state == .cancelled, open: opens) {
            FollowUpTile(followUp: f, bot: bot(for: f), muted: ended || cancelling)
        }
        .overlay(alignment: .trailing) {
            if cancelling {
                Button("Undo") { cancels.undo(f.id) }
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .padding(.horizontal, 14).padding(.vertical, 6)
                    .background(Palette.bubbleAgent, in: Capsule())
                    .buttonStyle(.plain)
                    .padding(.trailing, 12)
            } else if canCancel {
                Button { cancels.start(f) } label: {
                    Image(systemName: "xmark").font(.system(size: 12, weight: .semibold)).foregroundStyle(Palette.secondary)
                        .frame(width: 30, height: 30).background(Palette.bubbleAgent, in: Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Cancel follow-up")
                .padding(.trailing, 12)
            }
        }
        .contextMenu {
            if f.source != nil { Button("Open message", systemImage: "bubble.left") { open(f) } }
            if canCancel { Button("Cancel follow-up", systemImage: "xmark", role: .destructive) { cancels.start(f) } }
        }
        // Swiping the row away cancels too (a List's swipe actions need a List; the page is a plain scroll).
        .simultaneousGesture(DragGesture(minimumDistance: 30).onEnded { drag in
            if canCancel, drag.translation.width < -80, abs(drag.translation.height) < 40 { cancels.start(f) }
        })
        .accessibilityElement(children: .contain)
    }

    private func bot(for f: KithFollowUp) -> Bot? { (f.botId ?? botId).flatMap { store.bots[$0] } }

    /// The source message's chat opens. TODO(#1761): once `BotStore.jump(chat:entry:thread:factAt:)` has merged, call it
    /// here with `source.entry` and `source.thread` so the message lands centred and flashed.
    private func open(_ f: KithFollowUp) {
        guard let source = f.source, store.bots[source.chat] != nil, let accounts else { return }
        dismiss()
        accounts.selection = BotReference(accountId: accounts.selection?.accountId, computerId: store.computer.id, botId: source.chat)
    }

    private func remove(_ f: KithFollowUp) async -> Bool {
        guard let client = store.client, let bot = f.botId ?? botId else {
            error = "Couldn't cancel the follow-up"
            return false
        }
        do {
            let response = try await client.kithSchedule(botId: bot, id: f.jobId, op: ScheduleOp.remove.rawValue)
            if response.info == nil { throw ScheduleError(message: response.error ?? "kith has no answer") }
            error = nil
            await changed(response)
            return true
        } catch {
            self.error = error.localizedDescription
            return false
        }
    }
}

/// The time tile: the day over the time, the setting agent's face at 19 pt on the corner with a ring in the page colour.
/// Held ones are outlined at the new time, ended ones muted. TODO: replace with `TimeTile` when the kit has one.
private struct FollowUpTile: View {
    let followUp: KithFollowUp
    let bot: Bot?
    let muted: Bool

    var body: some View {
        let tile = followUp.tile()
        RoundedRectangle(cornerRadius: 12, style: .continuous)
            .fill(followUp.isHeld ? Color.clear : Palette.bubbleAgent)
            .overlay {
                if followUp.isHeld {
                    RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Palette.secondary, lineWidth: 1)
                }
            }
            .overlay {
                // Lifted 5 pt so the agent face on the corner never covers the time.
                VStack(spacing: 1) {
                    Text(tile.day).font(.system(size: 9, weight: .bold)).foregroundStyle(Palette.secondary)
                    Text(tile.time).font(.system(size: 14, weight: .semibold).monospacedDigit()).foregroundStyle(Palette.text)
                }
                .offset(y: -5)
            }
            .opacity(muted ? 0.55 : 1)
            .overlay(alignment: .bottomTrailing) {
                if let bot {
                    BotAvatar(bot: bot, size: 19)
                        .overlay(Circle().strokeBorder(Palette.background, lineWidth: 2).padding(-1))
                        .offset(x: 7, y: 7)
                }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(tile.day.capitalized) \(tile.time)")
    }
}
