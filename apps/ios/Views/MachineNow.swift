import KithKit
import KithUI
import SwiftUI

/// "Right now" on a computer's page: how the Mac is doing, in a few quiet rows (docs/design: UI for human attention).
/// Owner only; the caller shows it for a computer this account owns. Numbers come from `BotStore.machineHealth`.
struct MachineNow: View {
    let store: BotStore
    let stale: Bool

    var body: some View {
        // The page shows every health problem; the card in Settings shows the higher one.
        let problems = ComputerProblem.list(store: store, isStale: stale, hasPage: true).filter(\.isHealth)
        ForEach(Array(problems.enumerated()), id: \.offset) { _, problem in
            MacProblemCard(problem: problem, details: nil, reconnect: {}, pairAgain: {}, showsAction: false)
        }
        content
    }

    @ViewBuilder private var content: some View {
        if store.mismatch == nil, !stale {
            switch store.connection {
            case let .computerOffline(lastSeen):
                if let lastSeen {
                    CardSection("Right now") { note("Last seen \(RelativeTime.day(lastSeen))") }
                }
            case .online:
                if let health = store.machineHealth {
                    CardSection("Right now") {
                        if MachineHealth.isUnknown(health) {
                            note("Update Kith on this Mac to see how it's doing.")
                        } else {
                            ForEach(Array(MachineHealth.rows(health).enumerated()), id: \.offset) { _, row in RowView(row: row) }
                        }
                        if let at = store.machineHealthAt { Updated(at: at) }
                    }
                }
            default: EmptyView()
            }
        }
    }

    private func note(_ text: String) -> some View {
        Text(text).font(.subheadline).foregroundStyle(Palette.secondary).frame(maxWidth: .infinity, alignment: .leading)
    }

    private struct RowView: View {
        let row: MachineHealth.Row

        var body: some View {
            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .firstTextBaseline) {
                    Text(row.title).foregroundStyle(Palette.text)
                    Spacer(minLength: 12)
                    Text(row.value).font(.subheadline).foregroundStyle(Palette.secondary).multilineTextAlignment(.trailing)
                }
                if let meter = row.meter { MeterBar(meter: meter) }
            }
            .accessibilityElement(children: .combine)
        }
    }

    /// A thin bar: ink at low opacity, amber when strained. Always next to a word, never alone.
    private struct MeterBar: View {
        let meter: MachineHealth.Meter

        var body: some View {
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(Palette.ink.opacity(0.08))
                    Capsule().fill(meter.strained ? Palette.warning : Palette.ink.opacity(0.35))
                        .frame(width: geo.size.width * min(max(meter.fraction, 0), 1))
                }
            }
            .frame(height: 4)
            .accessibilityHidden(true)
        }
    }

    private struct Updated: View {
        let at: Date

        var body: some View {
            TimelineView(.periodic(from: .now, by: 1)) { context in
                Text(MachineHealth.updated(max(0, Int(context.date.timeIntervalSince(at)))))
                    .font(.footnote).foregroundStyle(Palette.muted)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}

extension ComputerProblem {
    /// A held-run or low-space problem, as opposed to a connection one.
    var isHealth: Bool {
        switch kind {
        case .overloaded, .shortOnMemory, .lowSpace: true
        case .offline, .unreachable, .unauthorized: false
        }
    }
}

/// Reads the Mac's health every `interval` while the view is on screen and the app is in front; stops on disappear
/// and on backgrounding. A failed read keeps the last answer (see `BotStore.refreshMachineHealth`).
struct MachineHealthPolling: ViewModifier {
    let interval: Duration
    let refresh: @MainActor () async -> Void
    @Environment(\.scenePhase) private var phase

    func body(content: Content) -> some View {
        content.task(id: phase == .active) {
            guard phase == .active else { return }
            while !Task.isCancelled {
                await refresh()
                try? await Task.sleep(for: interval)
            }
        }
    }
}

extension View {
    func machineHealthPolling(every interval: Duration, _ refresh: @escaping @MainActor () async -> Void) -> some View {
        modifier(MachineHealthPolling(interval: interval, refresh: refresh))
    }
}
