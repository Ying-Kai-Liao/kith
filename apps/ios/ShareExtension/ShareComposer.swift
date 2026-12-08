import KithKit
import SwiftUI

/// The share sheet's one screen (KithKit's ShareComposeView) over this account's chats from the App Group.
struct ShareComposer: View {
    let content: ShareContent
    let context: SharedStore.Context
    let preselected: BotReference?
    let finish: () -> Void
    let cancel: () -> Void

    var body: some View {
        ShareComposeView(
            content: content,
            chats: context.bots.filter { !$0.bot.hidden }.sorted { ($0.bot.lastAt, $1.bot.name) > ($1.bot.lastAt, $0.bot.name) },
            accountId: context.accountID,
            macNames: Dictionary(context.computers.map { ($0.id, $0.name) }, uniquingKeysWith: { first, _ in first }),
            lastTarget: context.lastShareTarget,
            preselected: preselected,
            queue: { context.queueShare($0) },
            finish: finish,
            cancel: {
                content.discard()
                cancel()
            }
        )
    }
}
