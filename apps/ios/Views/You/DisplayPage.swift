import KithKit
import KithUI
import SwiftUI

/// You › Display: how Kith looks and how chats are ordered on this iPhone.
struct DisplayPage: View {
    @Environment(AccountStore.self) private var accounts
    @AppStorage(AppearancePreference.key) private var appearance = AppearancePreference.system.rawValue
    @AppStorage(TextSizePreference.key) private var textSize = TextSizePreference.system.rawValue
    @AppStorage(CrewOrderMode.storageKey) private var crewOrder = CrewOrderMode.automatic.rawValue

    /// Reply cards are the computer owner's switch; a person invited to one has no computer of their own to set it on.
    private var owner: BotStore? {
        let owned = accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }.first
        #if DEBUG
        // The demo has no host to ask, so its shot gets the first computer to show the section.
        if DemoScreens.name == "you-display" { return owned ?? accounts.computers.compactMap { accounts.store(for: $0.id) }.first }
        #endif
        return owned
    }

    var body: some View {
        PageScroll {
            PageSection("Look") {
                SettingMenuRow("Appearance", icon: "circle.lefthalf.filled", selection: $appearance,
                               options: AppearancePreference.allCases.map { ($0.rawValue, $0.label) })
                SettingMenuRow("Text size", icon: "textformat.size", selection: $textSize,
                               options: TextSizePreference.allCases.map { ($0.rawValue, $0.label) })
                PageFooter("Appearance and text size follow iOS Settings by default. Light, Dark, Small, Large and Extra large replace them inside Kith.") // pronoun-ok: about bots, agents or things
            }
            PageSection("Chats") {
                SettingMenuRow("Chat order", icon: "person.2", selection: $crewOrder,
                               options: CrewOrderMode.allCases.map { ($0.rawValue, $0.label) })
                PageFooter(crewOrder == CrewOrderMode.manual.rawValue
                           ? "Your drag order for every room, synced to your computers. Pinned rooms stay on top."
                           : "Pinned rooms first, then rooms that need you, then working, then recent. Pinned rooms can still be dragged.")
            }
            if let owner {
                ReplyCardsPageSection(store: owner)
            }
        }
        .page("Display", pushed: true)
    }
}

/// The owner's switch for reply cards, in the page kit. Hidden until the host answers, so an older host never shows it.
private struct ReplyCardsPageSection: View {
    let store: BotStore
    @State private var on: Bool?
    @State private var error: String?

    var body: some View {
        if let on {
            PageSection("Replies") {
                SettingToggleRow("Result cards for replies", icon: "rectangle.on.rectangle",
                                 isOn: Binding(get: { on }, set: { next in Task { await set(next) } }))
                if let error {
                    PageErrorLine(error)
                } else {
                    PageFooter("Lets a reply that reads like a result become a card. The card uses the reply's own words and the reply stays one tap away.")
                }
            }
        } else {
            Color.clear.frame(height: 0)
                .task(id: store.computer.id) {
                    #if DEBUG
                    if DemoScreens.name == "you-display" { on = true; return }
                    #endif
                    on = try? await store.client?.replyCards()
                }
        }
    }

    private func set(_ next: Bool) async {
        guard let client = store.client else { return }
        on = next
        error = nil
        do {
            on = try await client.replyCards(enabled: next)
        } catch {
            on = !next
            self.error = error.localizedDescription
        }
    }
}
