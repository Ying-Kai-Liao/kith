import KithKit
import SwiftUI

/// One bot from outside: how it stands, its conversations (the computer's owner only), and the way to remove it.
/// What it can ask is fixed when it is invited: to change it, remove the bot and invite it again. Pushed from Your bots
/// (`root: false`, Back "Your bots") or the root of a sheet (Close).
public struct BotDetailView: View {
    let botId: String
    let viewer: BotViewer
    let store: BotStore
    let root: Bool
    @Environment(\.dismiss) private var pop
    @Environment(\.dismissModal) private var dismiss
    @Environment(AccountStore.self) private var accounts: AccountStore?
    @State private var sheet: BotSheetTarget?
    /// The last row seen, so the page still reads after the bot leaves the list.
    @State private var last: BotGuest

    /// `askRemove` is kept for the People demo shots; the end button owns its dialog now, so it no longer opens it.
    public init(bot: BotGuest, viewer: BotViewer, store: BotStore, root: Bool = true, askRemove: Bool = false) {
        botId = bot.botId
        self.viewer = viewer
        self.store = store
        self.root = root
        _last = State(initialValue: bot)
    }

    private var guests: BotGuestStore { store.botGuests }
    private var bot: BotGuest { guests.bot(botId) ?? last }
    private var ownerName: String { store.ownerCalled }

    public var body: some View {
        let bot = bot
        InnerPage(bot.name, root: root, back: "Your bots", thing: true) {
            BotGuestAvatar(provider: bot.provider, size: 64)
        } context: {
            PageStatus(stateWord(bot), dot: dot(bot))
        } content: {
            if viewer == .owner, !bot.conversations.isEmpty {
                PageSection("In chats") {
                    PageGrid { ForEach(bot.conversations) { conversation in conversationRow(conversation) } }
                }
            }
            let details = facts(bot)
            if !details.isEmpty {
                PageSection("Details") {
                    PageGrid {
                        ForEach(details, id: \.title) { fact in
                            SettingRow(fact.title, icon: fact.icon) { Text(fact.value).font(.subheadline).foregroundStyle(Palette.secondary) }
                        }
                    }
                }
            }
            if let error = guests.error { PageErrorLine(error) }
            PageFooter("\(bot.name) can ask your agents for work. It can't see your files.")
            if !bot.state.isEnded {
                PageEndButton("Remove \(bot.name)", role: .destructive,
                              confirm: (title: "Remove \(bot.name)?", message: removeMessage(bot), action: "Remove")) {
                    Task { if await guests.remove(botId) { leave() } }
                }
                .disabled(guests.busy)
            }
        }
        .summary { SummaryRow(primary: subtitle(bot)) }
        .actions { actions(bot) }
        .onChange(of: guests.bot(botId)) { _, new in if let new { last = new } }
        .botSheets($sheet, viewer: viewer)
    }

    /// Back to where the page came from: the list it was pushed from, or closing the sheet it is the root of.
    private func leave() { if root { dismiss() } else { pop() } }

    /// One pill: the host has no pause for a bot guest, so there is no Pause to pair with it. An invite that is still
    /// waiting gets a new link instead.
    @ViewBuilder private func actions(_ bot: BotGuest) -> some View {
        if bot.state == .invited {
            BotPagePill(title: "New link", systemImage: "link") {
                Task { if let next = await BotSheetTarget.newLink(for: bot, on: store) { sheet = next } }
            }
            .disabled(guests.busy)
        } else if let chat = latestChat(bot) {
            BotPagePill(title: "Message", systemImage: "bubble.left") { openChat(chat) }
        }
    }

    /// The bot's newest conversation whose chat this computer has.
    private func latestChat(_ bot: BotGuest) -> BotGuestConversation? {
        bot.conversations.filter { BotGuestRowModel.opens($0, chats: store.bots) }.max { ($0.last ?? .distantPast) < ($1.last ?? .distantPast) }
    }

    private func openChat(_ conversation: BotGuestConversation) {
        guard let accounts, let chat = conversation.chatBotId else { return }
        dismiss()
        // The chat shows the conversation's notice with its chip; this goes straight to the thread.
        store.pendingThread = conversation.threadRoot.map { PendingThread(chat: chat, root: $0) }
        accounts.selection = BotReference(accountId: accounts.accountId, computerId: store.computer.id, botId: chat)
    }

    private func facts(_ bot: BotGuest) -> [(title: String, icon: String, value: String)] {
        var rows: [(title: String, icon: String, value: String)] = []
        if let joined = bot.joined { rows.append(("Joined", "calendar", joined.formatted(date: .abbreviated, time: .shortened))) }
        if let seen = bot.lastSeen { rows.append(("Last asked", "clock", seen.formatted(date: .abbreviated, time: .shortened))) }
        if let by = BotGuestRowModel.allowedBy(bot, viewer: viewer, ownerName: ownerName) { rows.append(("Allowed by", "checkmark.shield", by)) }
        if let limits = BotGuestRowModel.limits(bot) { rows.append(("Limits", "gauge", limits)) }
        return rows
    }

    private func dot(_ bot: BotGuest) -> PageStatusDot {
        switch bot.state {
        case .active: bot.connected ? .ok : .off
        case .pending: .attention
        default: .off
        }
    }

    private func stateWord(_ bot: BotGuest) -> String {
        switch bot.state {
        case .invited: "Invited"
        case .joining: "Joining"
        case .pending: "Waiting for an answer"
        case .active: bot.connected ? "Online now" : "Active"
        case .denied: "Denied"
        case .revoked: "Removed"
        case .unknown: "Unknown"
        }
    }

    private func subtitle(_ bot: BotGuest) -> String {
        if viewer == .owner, bot.ownerPerson != nil {
            return "\(bot.ownerName ?? "Someone")'s \(bot.providerTitle) bot"
        }
        return "\(bot.providerTitle) bot"
    }

    private func removeMessage(_ bot: BotGuest) -> String {
        var text = "\(bot.name) can't ask your agents any more, and anything it's running stops. Its conversations stay here."
        if viewer == .owner, bot.ownerPerson != nil {
            text += bot.ownerName.map { " \($0)'s access stays." } ?? " The owner's access stays."
        }
        return text
    }

    @ViewBuilder private func conversationRow(_ conversation: BotGuestConversation) -> some View {
        let opens = BotGuestRowModel.opens(conversation, chats: store.bots)
        PageRow(title: conversation.originLabel ?? conversation.agent,
                subtitle: AgentName.display(conversation.agent, in: store.bots.values),
                trailing: conversation.last.map { PageRowTrailing.text(RelativeTime.day($0)) } ?? PageRowTrailing.none,
                open: opens ? { openChat(conversation) } : nil) {
            agentAvatar(conversation.agent, size: 46)
        }
    }

    @ViewBuilder private func agentAvatar(_ agent: String, size: CGFloat) -> some View {
        if let room = store.bots.values.first(where: { $0.hqAgent == agent }) {
            CharacterAvatar(bot: room, size: size, animated: false)
        } else {
            Circle().fill(Palette.ink.opacity(0.06)).frame(width: size, height: size)
        }
    }
}

/// The page's single action pill (Message, New link): ink, like the first of a `PagePillPair`.
private struct BotPagePill: View {
    let title: String
    let systemImage: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                Image(systemName: systemImage).font(.system(size: 14, weight: .semibold))
                Text(title).lineLimit(1)
            }
            .font(.callout.weight(.semibold))
            .foregroundStyle(Palette.background)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 12)
            .background(Palette.text, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
    }
}
