import KithKit
import SwiftUI

/// What the agent page's Share pill opens: the app's Share sheet (people, card, Someone new), which lives in the app
/// target. The app sets it once at its root; nil elsewhere, where the pill is not shown.
public struct AgentShareSheet: Sendable {
    public var make: @MainActor (_ store: BotStore, _ agent: String, _ name: String) -> AnyView

    public init(make: @escaping @MainActor (_ store: BotStore, _ agent: String, _ name: String) -> AnyView) {
        self.make = make
    }
}

private struct AgentShareSheetKey: EnvironmentKey {
    nonisolated(unsafe) static let defaultValue: AgentShareSheet? = nil
}

public extension EnvironmentValues {
    var agentShareSheet: AgentShareSheet? {
        get { self[AgentShareSheetKey.self] }
        set { self[AgentShareSheetKey.self] = newValue }
    }
}
