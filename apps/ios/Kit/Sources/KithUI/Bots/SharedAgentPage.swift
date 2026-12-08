import KithKit
import SwiftUI
import UIKit

/// An agent the owner shared with an invited person: its face, name and line, Message and Call, then what the person
/// has of it. No memory, keys, routines or settings (those are the owner's), no "stop using" (the host has no member
/// method for it yet), and no notifications, mute or hide (a per-chat setting is the owner's call too).
struct SharedAgentPage: View {
    let botId: String
    let call: CallAction?
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var usage: HostContract.MyUsageAgent?
    @State private var ownerFromCard: String?
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?
    @Environment(AccountStore.self) private var accountStore: AccountStore?
    /// The guest's own accounts on this computer; nil until the host answers (an older host never does).
    @State private var accounts: OwnAccountsModel?
    @State private var accountsHost: (any OwnAccountsHost)?
    @State private var connecting: OwnAccountConnectModel?
    @State private var showConnect = false
    @State private var accountPage: OwnService?
    @State private var toast: String?

    private var bot: Bot? { model.bots[botId] }
    private var agent: String { bot?.hqAgent ?? "" }

    private var owner: String {
        InviteeCrew.owner(roomOwner: ownerFromCard ?? model.myRooms.values.compactMap(\.ownerName).first, inviter: nil, computerName: model.hostName)
    }

    private func agentName(_ id: String) -> String { model.bots.values.first { $0.hqAgent == id }?.name ?? id }

    /// "Kai's Studio Mac"; a computer already named after its owner is not given the name twice.
    private var computerLine: String {
        model.hostName.localizedCaseInsensitiveContains(owner) ? model.hostName : "\(InviteeCrew.possessive(owner)) \(model.hostName)"
    }

    var body: some View {
        Group {
            if let accounts, let service = accountPage {
                OwnAccountPage(model: accounts, service: service, owner: owner, computer: computerLine, name: agentName,
                               back: { accountPage = nil }, reconnect: { startConnect(service) },
                               disconnected: { accountPage = nil; toast = OwnAccountWords.disconnected })
            } else {
                page
            }
        }
        .ownToast($toast)
        .kithSheet(isPresented: $showConnect) {
            if let connecting {
                OwnAccountConnectSheet(model: connecting, owner: owner, computer: model.hostName, name: agentName) { Task { await accounts?.load() } }
            }
        }
    }

    private func startConnect(_ service: OwnService) {
        guard let accounts, let accountsHost else { return }
        let sheet = OwnAccountConnectModel(host: accountsHost, service: service, agents: accounts.allowedAgents)
        #if DEBUG
        if let phase = DemoScreens.ownAccounts?.phase { sheet.demoSet(phase) }
        #endif
        connecting = sheet
        showConnect = true
    }

    /// "Ask Kai": the chat with the owner opens with the line typed, not sent.
    private func askOwner(_ draft: String) {
        guard let chats, let contact = OwnerChat.contact(owner: owner, computerId: model.computer.id, in: chats.contacts) else {
            // No chat with the owner here: the line goes to the clipboard so it can be sent by hand.
            UIPasteboard.general.string = draft
            toast = "Copied. Send it to \(owner)."
            return
        }
        chats.setDraft(draft, for: contact.contactId)
        accountStore?.selection = PersonChatRoute.ref(contact.contactId)
        dismiss()
    }

    private var page: some View {
        PageScroll {
            if let bot {
                IdentityHeader(name: bot.name) {
                    CharacterAvatar(bot: bot, size: 56)
                } context: {
                    if !bot.description.isEmpty { PageContextLine(bot.description) }
                } actions: {
                    HStack(spacing: 10) {
                        PagePill(title: "Message", systemImage: "bubble.left.fill") { dismiss() }
                        if let call {
                            PagePill(title: "Call", systemImage: "phone.fill", action: call.start)
                                .disabled(call.blocked != nil).opacity(call.blocked == nil ? 1 : 0.4)
                        }
                    }
                }
                .padding(.trailing, 36)
                glance
                if let accounts {
                    OwnAccountsSection(model: accounts, agent: agent, agentName: bot.name, owner: owner, connect: startConnect(_:),
                                       open: { accountPage = $0 }, askOwner: askOwner(_:))
                }
            }
        }
        .overlay(alignment: .topTrailing) { closeButton }
        .task(id: "\(botId)/\(agent)") { await load() }
    }

    /// Her use and what she can do, as one card of rows. Either row is left out when the host doesn't say.
    @ViewBuilder private var glance: some View {
        let spend = SharedAgentGlance.usage(usage, owner: owner)
        let access = SharedAgentGlance.access(AccessLevel.agentRole(agent, granted: model.hello?.grantedAgents), owner: owner)
        if spend != nil || access != nil {
            CardSection {
                if let spend { SheetRow(title: spend.title, detail: spend.detail) }
                if let access { SheetRow(title: access.title, detail: access.detail) }
            }
            .environment(\.cardStyle, .outlined)
            .environment(\.noteLines, 2)
        }
    }

    private var closeButton: some View {
        Button { dismiss() } label: {
            Image(systemName: "xmark")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(Palette.muted)
                .frame(width: 28, height: 28)
                .background(Palette.panel, in: Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Close details")
        .padding(.top, 14)
        .padding(.horizontal, 16)
    }

    /// An older host knows neither method: the card and the usage row simply stay out.
    private func load() async {
        guard !agent.isEmpty else { return }
        #if DEBUG
        if DemoScreens.isInvitee { usage = DemoScreens.inviteeUsage(agent) }
        if let demo = DemoScreens.ownAccounts {
            accountsHost = demo.host
            accounts = demo.model
            accountPage = demo.page
            if demo.connecting { startConnect(.googleDrive) }
            return
        }
        if DemoScreens.isInvitee { return }
        #endif
        guard let client = try? await model.ready() else { return }
        accountsHost = client
        let mine = OwnAccountsModel(host: client)
        await mine.load()
        accounts = mine.unsupported ? nil : mine
        if let card = try? await client.agentCard(agent: agent) { ownerFromCard = card.ownerName }
        if let mine = try? await client.myUsage() { usage = mine.agents.first { $0.agent == agent } }
    }
}
