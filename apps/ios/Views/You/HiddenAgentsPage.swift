import KithKit
import KithUI
import SwiftUI

/// You › Hidden agents: the agents hidden from the chat list, across every computer, each with Unhide.
struct HiddenAgentsPage: View {
    @Environment(AccountStore.self) private var accounts

    /// How many agents are hidden across all computers: You shows its row only when this is above zero.
    static func hiddenCount(in accounts: AccountStore) -> Int {
        accounts.computers.compactMap { accounts.store(for: $0.id) }.reduce(0) { $0 + $1.hiddenBots.count }
    }

    private struct HiddenBot: Identifiable {
        let store: BotStore
        let bot: Bot
        let id: String
    }

    private var hiddenBots: [HiddenBot] {
        accounts.computers.compactMap { accounts.store(for: $0.id) }.flatMap { store in
            store.hiddenBots.map { HiddenBot(store: store, bot: $0, id: "\(store.computer.id)/\($0.id)") }
        }
    }

    var body: some View {
        InnerPage("Hidden agents", back: "You") {
            TileIcon(systemName: "eye.slash").frame(width: 36, height: 36)
        } context: {
            EmptyView()
        } content: {
            // No section title or count line: the page's own title already says it.
            if hiddenBots.isEmpty {
                PageEmptyLine("No hidden agents.", hint: "Hide one from its page in Crew.")
            } else {
                PageGrid {
                    ForEach(hiddenBots) { item in
                        let store = item.store, bot = item.bot
                        // A second tap is harmless: it sets the same value, and the row is gone after the first.
                        PageRow(title: bot.name, subtitle: "", trailing: .pill("Unhide") {
                            withAnimation(Motion.layout) { store.setHidden(bot, false) }
                        }) {
                            CharacterAvatar(bot: bot, size: 46, animated: false)
                        }
                    }
                }
            }
        }
    }
}
