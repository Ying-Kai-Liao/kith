import KithKit
import KithUI
import SwiftUI

/// A Mac that needs you: offline, out of reach, or no longer letting this iPhone in. It sits at the top of
/// Settings and clears itself when the connection changes, so it has no dismiss button. The rule for when
/// it shows is `ComputerProblem`; a version mismatch is the update card's, never this one.
struct MacProblemCard: View {
    let problem: ComputerProblem
    /// Opens the computer's page; nil for a computer joined by invite, which has none.
    let details: (() -> Void)?
    let reconnect: () -> Void
    let pairAgain: () -> Void
    /// False on the Mac's own page, where "Open <name>" would open the page it is on.
    var showsAction = true
    @ScaledMetric(relativeTo: .body) private var buttonHeight: CGFloat = 40

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: icon)
                    .font(.system(size: 22, weight: .light))
                    .foregroundStyle(Palette.muted)
                    .frame(width: 28)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.system(size: 15, weight: .semibold)).foregroundStyle(Palette.ink)
                    Text(detail).font(.system(size: 13)).foregroundStyle(Palette.secondary)
                }
                Spacer(minLength: 0)
            }
            // One element to read; the buttons stay their own.
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(title). \(detail)")

            if showsAction { HStack(spacing: 8) {
                if problem.isHealth {
                    // Nothing to reconnect: the one action opens the Mac's page, where the numbers are.
                    Button("Open \(problem.name)") { details?() }.buttonStyle(ProblemButtonStyle(primary: true, height: buttonHeight))
                } else {
                    if let details {
                        Button("Details", action: details).buttonStyle(ProblemButtonStyle(primary: false, height: buttonHeight))
                    }
                    Button(action, action: isAccess ? pairAgain : reconnect).buttonStyle(ProblemButtonStyle(primary: true, height: buttonHeight))
                }
            } }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.panel, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
    }

    private var isAccess: Bool { problem.isAccess }
    private var action: String { problem.actionTitle }
    private var icon: String { problem.icon }
    private var title: String { problem.title }
    private var detail: String { problem.detail }
}

extension ComputerProblem {
    var isAccess: Bool { if case .unauthorized = kind { true } else { false } }
    var actionTitle: String { isAccess ? "Pair again" : "Reconnect" }

    var icon: String {
        switch kind {
        case .offline: "desktopcomputer.trianglebadge.exclamationmark"
        case .unreachable: "wifi.slash"
        case .unauthorized: "lock.slash"
        case .overloaded, .shortOnMemory: "gauge.with.dots.needle.67percent"
        case .lowSpace: "internaldrive"
        }
    }

    var title: String {
        switch kind {
        case .offline: "\(name) is offline"
        case .unreachable: "Can't reach \(name)"
        case .unauthorized: "\(name) stopped letting this iPhone in"
        case .overloaded: "\(name) is overloaded"
        case .shortOnMemory: "\(name) is short on memory"
        case .lowSpace: "\(name) is almost out of space"
        }
    }

    var detail: String {
        switch kind {
        case let .offline(lastSeen):
            let back = "Its agents pick up again when it's back."
            return lastSeen.map { "Last seen \(RelativeTime.day($0)). \(back)" } ?? back
        case .unreachable:
            return "This iPhone can't connect to it right now."
        case let .unauthorized(message):
            return message.isEmpty ? "Access was removed on the Mac." : message
        case let .overloaded(processes, waiting):
            let agents = "\(waiting) \(MachineHealth.plural(waiting, "agent is", "agents are")) waiting to start."
            guard let processes else { return "Too many agents are running, so \(agents)" }
            return "\(processes) Claude \(MachineHealth.plural(processes, "process is", "processes are")) running, so \(agents)"
        case let .shortOnMemory(waiting):
            return "\(waiting) \(MachineHealth.plural(waiting, "agent is", "agents are")) waiting until memory frees up."
        case let .lowSpace(disk, freeBytes, holdsAgents):
            return "\(MachineHealth.size(freeBytes)) left on \(disk), \(holdsAgents ? "where your agents keep their work" : "where Kith runs")."
        }
    }
}

/// The Mac page's problem block (board v5): a `PageAlert` with the one action the problem has. A Mac that is off is
/// "asleep or off" and says how many agents wait; a held run or low space has no action here (the host only reports it).
struct MacProblemAlert: View {
    let problem: ComputerProblem
    /// The agents on the Mac, for the offline line.
    var agents = 0
    let reconnect: () -> Void
    let pairAgain: () -> Void

    var body: some View {
        PageAlert(systemImage: symbol, title: title, detail: detail, action: action)
    }

    private var isOffline: Bool { if case .offline = problem.kind { true } else { false } }

    private var symbol: String { isOffline ? "moon.fill" : "exclamationmark.triangle.fill" }

    private var title: String { isOffline ? "\(problem.name) is asleep or off" : problem.title }

    private var detail: String {
        guard isOffline else { return problem.detail }
        let who = agents == 0 ? "Its agents" : agents == 1 ? "Its 1 agent" : "Its \(agents) agents"
        return "\(who) and their routines wait until it's back."
    }

    private var action: PageAlert.Action? {
        if problem.isHealth { return nil }
        // A sleeping Mac comes back by itself, so its Reconnect is the quiet one.
        return .init(problem.actionTitle, prominent: !isOffline, run: problem.isAccess ? pairAgain : reconnect)
    }
}

/// 40-tall, radius 12: the card's Details (the page's ground on the panel) and its main action (ink).
private struct ProblemButtonStyle: ButtonStyle {
    let primary: Bool
    let height: CGFloat

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 15, weight: .semibold))
            .foregroundStyle(primary ? Palette.background : Palette.ink)
            .frame(maxWidth: .infinity, minHeight: height)
            .background(primary ? Palette.ink : Palette.background, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .opacity(configuration.isPressed ? 0.85 : 1)
            .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
    }
}
