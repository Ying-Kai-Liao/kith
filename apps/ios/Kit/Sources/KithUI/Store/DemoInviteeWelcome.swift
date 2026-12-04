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
        store.entries["demo"] = []
        if DemoScreens.name == "invitee-welcome-group" {
            let welcome = HostContract.Welcome(ownerName: "Kai", items: [
                Item(kind: .agent, id: "designer", name: "Designer", level: .work, line: "Designs screens and pages"),
                Item(kind: .agent, id: "product-lead", name: "Product lead", level: .ask, line: "Keeps the product plan and backlog"),
                Item(kind: .group, id: "demo", name: "5 Dec demo", level: .ask, line: "Designer and Product lead"),
            ], starters: ["Show me what the dashboard looks like", "What is on the backlog this week?"])
            store.myRooms["demo"]?.welcome = welcome
        } else if var bot = store.bots["designer"] {
            bot.welcome = HostContract.Welcome(ownerName: "Kai", items: [
                Item(kind: .agent, id: "designer", name: "Designer", level: .ask, line: "Designs screens and pages"),
            ], starters: ["What can you help me with?", "Explain the new onboarding flow"])
            store.bots["designer"] = bot
        }
    }
}
#endif
