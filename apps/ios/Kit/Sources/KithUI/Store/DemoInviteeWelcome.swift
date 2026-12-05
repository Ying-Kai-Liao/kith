#if DEBUG
import KithKit
import Foundation

/// The `invitee-welcome-group` and `invitee-welcome-agent` demos: Jasmine's first look at the group "5 Dec demo" and at Kai's
/// Designer, each with the welcome card and starter chips the host sends an invited person (designer onboard_gen.py).
extension DemoScreens {
    public static var isInviteeWelcome: Bool { name == "invitee-welcome-group" || name == "invitee-welcome-agent" }
    /// The chat the demo opens.
    public static var inviteeWelcomeChat: String { name == "invitee-welcome-agent" ? "designer" : inviteeGroupId }
}

extension AccountStore {
    @MainActor
    static func seedInviteeWelcome(_ store: BotStore) {
        typealias Item = HostContract.WelcomeItem
        // The name Crew and the member line show for the agent, so the card never says another one.
        func name(_ id: String) -> String { store.bots[id]?.name ?? id }
        store.entries["demo"] = []
        store.historyComplete.insert("demo")
        if DemoScreens.name == "invitee-welcome-group" {
            let welcome = HostContract.Welcome(ownerName: "Kai", items: [
                Item(kind: .agent, id: "designer", name: name("designer"), level: .ask, line: "Designs screens and pages"),
                Item(kind: .agent, id: "product-lead", name: name("product-lead"), level: .ask, line: "Keeps the product plan and backlog"),
                Item(kind: .group, id: "demo", name: "5 Dec demo", level: .ask, line: "\(name("designer")) and \(name("product-lead"))"),
            ], starters: ["Show me what the dashboard looks like", "What is on the backlog this week?"])
            store.myRooms["demo"]?.welcome = welcome
        } else if var bot = store.bots["designer"] {
            bot.welcome = HostContract.Welcome(ownerName: "Kai", items: [
                Item(kind: .agent, id: "designer", name: name("designer"), level: .ask, line: "Designs screens and pages"),
            ], starters: ["Show me what the dashboard looks like", "Explain the new onboarding flow"])
            store.bots["designer"] = bot
        }
    }
}
#endif
