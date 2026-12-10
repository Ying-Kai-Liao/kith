import KithKit
import SwiftUI
import UIKit

/// Finding the message a `BotStore.focusEntry` points at: held already, or in an older page, or gone.
enum FocusJump {
    /// At most this many older pages, and this long, before the message counts as gone.
    static let maxPages = 5
    static let timeLimit: Duration = .seconds(2)
    static let capsuleSeconds = 2.5
    static let goneText = "This message is no longer here"

    /// The Feed jump demos (`feed-open-*`, `feed-message-gone`) hold what a jump shows (the wash, the capsule) so the
    /// screenshot sees it whenever it is taken; nothing in the demo depends on a clock.
    static var holdsForShots: Bool {
        #if DEBUG
        DemoScreens.name.map { $0.hasPrefix("feed-open-") || $0 == "feed-message-gone" } == true
        #else
        false
        #endif
    }

    enum Outcome: Equatable {
        /// The row to scroll to (its entry id).
        case found(String)
        /// Not held after the paging allowed: open at the end and say so.
        case gone
        /// Nothing to land on (no entry and no time), or the request was cancelled.
        case none
    }

    /// The entry the focus points at among the entries held, or nil while it can't be known yet. With no entry the
    /// answer is the agent's first message at or after `factAt`; it is only final once the chat is held back to before
    /// that time (or all of it is held), so a later message is not taken while earlier ones are still on the computer.
    static func target(_ focus: BotStore.FocusEntry, in entries: [Entry], allHeld: Bool) -> String? {
        if let entry = focus.entry {
            return entries.contains { $0.id == entry || ThreadFeed.stableId($0) == entry } ? entry : nil
        }
        guard let at = focus.factAt else { return nil }
        let ms = Int64(at.timeIntervalSince1970 * 1000)
        let heldBack = allHeld || (entries.filter { $0.threadId == nil && $0.seq > 0 }.map(\.createdAt).min() ?? .max) <= ms
        guard heldBack else { return nil }
        return entries.filter { $0.kind == "agent" && $0.isChat && $0.threadId == nil && $0.createdAt >= ms }
            .min { $0.createdAt < $1.createdAt }?.id
    }

    /// Loads older pages until the focus is held. `entries` is read afresh each round; `ready` says the chat has synced.
    @MainActor
    static func run(_ focus: BotStore.FocusEntry, entries: () -> [Entry], canLoadOlder: () -> Bool, ready: () -> Bool,
                    loadOlder: () async -> Void, loadThread: (String) async -> Void,
                    limit: Duration = timeLimit, pages: Int = maxPages) async -> Outcome {
        if focus.entry == nil, focus.factAt == nil { return .none }
        let clock = ContinuousClock()
        let deadline = clock.now + limit
        var loaded = 0
        var threadTried = false
        while true {
            if Task.isCancelled { return .none }
            if let id = target(focus, in: entries(), allHeld: !canLoadOlder() && ready()) { return .found(id) }
            guard clock.now < deadline else { return .gone }
            if let thread = focus.thread, !threadTried, ready() {
                threadTried = true
                await loadThread(thread)
            } else if canLoadOlder(), loaded < pages {
                loaded += 1
                await loadOlder()
            } else if !ready() {
                try? await Task.sleep(for: .milliseconds(100))
            } else {
                return .gone
            }
        }
    }
}

/// Lands a `focusEntry` for one chat: pages for the message, and when it is gone puts the chat at its end with a capsule.
private struct FocusJumpDriver: ViewModifier {
    let chat: String
    let model: BotStore
    let entries: () -> [Entry]
    let canLoadOlder: () -> Bool
    let loadOlder: () async -> Void
    let loadThread: (String) async -> Void
    let onGone: () -> Void

    func body(content: Content) -> some View {
        content
            // A new request cancels the one still paging: the latest focus wins.
            .task(id: model.focusEntry) {
                guard let focus = model.focusEntry, focus.chat == chat else { return }
                switch await FocusJump.run(focus, entries: entries, canLoadOlder: canLoadOlder, ready: { model.caughtUp },
                                           loadOlder: loadOlder, loadThread: loadThread) {
                case .found(let id):
                    // A request with no entry now has one; the list reads it.
                    if focus.entry == nil, model.focusEntry == focus { model.focusEntry?.entry = id }
                case .gone:
                    guard model.focusEntry == focus else { return }
                    model.focusEntry = nil
                    onGone()
                    model.messageGone = true
                case .none:
                    if !Task.isCancelled, model.focusEntry == focus, focus.entry == nil { model.focusEntry = nil }
                }
            }
            .overlay(alignment: .top) {
                if model.messageGone {
                    Text(FocusJump.goneText)
                        .font(.footnote)
                        // Ink and a hairline: the grey on grey of the plain frost vanished over dark bubbles.
                        .foregroundStyle(Palette.ink)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .frosted(in: Capsule())
                        .overlay(Capsule().strokeBorder(Palette.ink.opacity(0.28), lineWidth: 1))
                        // Under the header.
                        .padding(.top, 100)
                        .transition(.opacity)
                        .task {
                            UIAccessibility.post(notification: .announcement, argument: FocusJump.goneText)
                            if FocusJump.holdsForShots { return }
                            try? await Task.sleep(for: .seconds(FocusJump.capsuleSeconds))
                            if !Task.isCancelled { model.messageGone = false }
                        }
                }
            }
            .animation(.easeOut(duration: 0.2), value: model.messageGone)
    }
}

extension View {
    /// Makes this chat answer `BotStore.focusEntry` for `chat` (see there).
    func focusJump(chat: String, model: BotStore, entries: @escaping () -> [Entry], canLoadOlder: @escaping () -> Bool,
                   loadOlder: @escaping () async -> Void, loadThread: @escaping (String) async -> Void = { _ in },
                   onGone: @escaping () -> Void) -> some View {
        modifier(FocusJumpDriver(chat: chat, model: model, entries: entries, canLoadOlder: canLoadOlder,
                                 loadOlder: loadOlder, loadThread: loadThread, onGone: onGone))
    }
}

extension UIView {
    /// The landed flash (one look for Feed, search and a quote tap): a rounded wash behind the message that shows at
    /// once, holds 0.3 s and fades over 1.4 s. Ink at 8% in light, white at 14% in dark; never the tint.
    func flash() {
        let wash = UIView(frame: bounds.insetBy(dx: 8, dy: 0))
        wash.isUserInteractionEnabled = false
        wash.layer.cornerRadius = 12
        wash.backgroundColor = UIColor { traits in
            traits.userInterfaceStyle == .dark ? UIColor.white.withAlphaComponent(0.14) : UIColor(Palette.ink).withAlphaComponent(0.08)
        }
        insertSubview(wash, at: 0)
        if FocusJump.holdsForShots { return }
        UIView.animate(withDuration: 1.4, delay: 0.3, options: [.allowUserInteraction]) {
            wash.alpha = 0
        } completion: { _ in wash.removeFromSuperview() }
    }
}
