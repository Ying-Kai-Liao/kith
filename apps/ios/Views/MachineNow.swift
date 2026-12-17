import KithKit
import KithUI
import SwiftUI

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
