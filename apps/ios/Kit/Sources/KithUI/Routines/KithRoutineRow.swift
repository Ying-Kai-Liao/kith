import KithKit
import SwiftUI

/// A routine's picture: its When as a `TimeTile` ("7:00", "2 h" over "every", "12:30" over "M–F"), or a glyph for one
/// an event or a link starts. A paused routine's tile dims.
struct RoutineTile: View {
    let job: KithSchedule
    var size: CGFloat = 46

    var body: some View {
        if let tile = job.tile() {
            TimeTile(big: tile.big, top: tile.top, size: size, dimmed: job.paused)
        } else {
            TileIcon(systemName: symbol, size: size)
        }
    }

    private var symbol: String {
        switch job.trigger?.type {
        case "webhook": "link"
        case "event": "bolt"
        default: "clock"
        }
    }
}

/// One routine in a list (Routines page board v4): the When as the picture, the title, one line saying when it runs and how
/// the last run went, and ONE thing at the end: a busy orb while it runs, "Run again" after a failure, else a chevron.
/// There is no switch here; Pause and Run now live on the routine's page. The row opens that page.
struct KithRoutineRow: View {
    let job: KithSchedule
    let busy: Bool
    let offline: Bool
    let open: () -> Void
    let runAgain: () -> Void

    var body: some View {
        let line = job.rowLine()
        PageRow(title: job.title, subtitle: line.text, shorter: line.shorter, trailing: trailing(line.end), warning: line.warning, warningColor: Palette.attention,
                // "Paused" is plain grey (secondary), not the dimmer tile text.
                dimmed: false, open: open) {
            RoutineTile(job: job)
        }
        // The row's own button opens the page, so the pill is a second button laid over its end.
        .overlay(alignment: .trailing) {
            if line.end == .runAgain {
                Button(action: runAgain) {
                    Text("Run again")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 7)
                        .background(Palette.bubbleAgent, in: Capsule())
                        .contentShape(Capsule())
                }
                .buttonStyle(PressScale())
                .disabled(busy || offline)
                .padding(.trailing, 12)
            }
        }
    }

    private func trailing(_ end: ScheduleRowLine.End) -> PageRowTrailing {
        switch end {
        case .chevron: .chevron
        case .busy: .busy
        // The pill is drawn over the row, not by it.
        case .runAgain: .none
        }
    }
}

/// Puts words in an agent's composer and opens its chat: where a failed routine's "Ask <agent>" and the agent page's
/// "Ask <agent> for a routine" go. Nothing is sent: the person reads it and sends.
@MainActor
enum RoutineChat {
    /// `leave` is what closes the agent's own sheet when the person came from its page; without it the sheet this runs in closes.
    static func open(botId: String, text: String, model: BotStore, accounts: AccountStore?, dismiss: DismissModalAction, leave: (() -> Void)? = nil) {
        let current = model.composerDraft(for: botId)
        model.setComposerDraft(current.isEmpty ? text : current + "\n" + text, for: botId)
        if let leave { leave() } else { dismiss() }
        if let accounts {
            accounts.selection = BotReference(accountId: accounts.selection?.accountId, computerId: model.computer.id, botId: botId)
        }
    }
}
