import KithKit
import KithUI
import SwiftUI

/// You › Kai: what one person shares with you. The agents and the computer that runs them, whose Claude account pays and
/// what it costs you, a line that says the owner's keys are never yours, and Leave.
struct YouSharerPage: View {
    let sharer: YouSharer
    @Environment(AccountStore.self) private var accounts
    @Environment(AppStore.self) private var app
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?
    @Environment(\.dismiss) private var pop
    @Environment(\.dismissModal) private var dismissModal
    @State private var usage: [HostContract.MyUsageAgent]?
    @State private var own: OwnAccountsModel?
    @State private var ownHost: (any OwnAccountsHost)?
    @State private var accountPage: OwnService?
    @State private var connecting: OwnAccountConnectModel?
    @State private var showConnect = false
    @State private var toast: String?
    @State private var leaving = false

    private var store: BotStore? { accounts.store(for: sharer.computerId) }

    private var bots: [Bot] { store?.roster.filter { !$0.isGroup } ?? [] }

    private var owner: String { sharer.owner }

    /// "Kai's Studio Mac"; a computer already named after its owner ("Kai's Mac") is not given the name twice.
    private var runsOn: String {
        sharer.host.localizedCaseInsensitiveContains(owner) ? sharer.host : "\(InviteeCrew.possessive(owner)) \(sharer.host)"
    }

    var body: some View {
        var page = InnerPage(owner, back: "You", thing: true) {
            PersonFace(name: owner, id: owner, size: 64)
        } context: {
            PageContextLine(thingLine)
        } content: {
            PageSection("Agents") {
                PageGrid {
                    // Every agent runs on this one computer, which the thing line names.
                    ForEach(bots) { bot in
                        PageRow(title: bot.name, subtitle: "") {
                            CharacterAvatar(bot: bot, size: 46, animated: false)
                        }
                    }
                }
            }

            if let own {
                YourAccountsSection(model: own, owner: owner, name: agentName, open: { accountPage = $0 }, connect: startConnect(_:))
            }

            PageSection("Paid by") {
                PageGrid { paidRow }
                PageFooter("\(owner) pays and sets the limit. The agents use \(InviteeCrew.possessive(owner)) keys, never yours.")
            }

            if canLeave { leaveButton }
        }
        if let contact {
            page = page.actions {
                HStack { PagePill(title: "Message", systemImage: "bubble.left") { openChat(contact) }; Spacer(minLength: 0) }
            }
        }
        return page
            .task(id: sharer.computerId) { await loadUsage(); await loadAccounts() }
            .navigationDestination(item: $accountPage) { service in
                if let own {
                    OwnAccountPage(model: own, service: service, owner: owner, computer: runsOn, name: agentName,
                                   back: { accountPage = nil }, reconnect: { startConnect(service) },
                                   disconnected: { accountPage = nil; toast = OwnAccountWords.disconnected })
                        .hidesSystemNavigationBar()
                }
            }
            .ownToast($toast)
            .kithSheet(isPresented: $showConnect) {
                if let connecting {
                    OwnAccountConnectSheet(model: connecting, owner: owner, computer: sharer.host, name: agentName) { Task { await own?.load() } }
                }
            }
    }

    /// "Shares 2 agents · on Studio Mac": the agents all run on the one computer this page is about.
    private var thingLine: String {
        "\(bots.count == 1 ? "Shares 1 agent" : "Shares \(bots.count) agents") · on \(sharer.host)"
    }

    /// The invitee's chat with the sharer, when the cloud knows it.
    private var contact: Contact? {
        guard let chats, chats.ready else { return nil }
        let invited = chats.contacts.filter { $0.role == .invitee && $0.live }
        return invited.first { PersonChatNames.display($0) == owner } ?? (invited.count == 1 ? invited.first : nil)
    }

    /// Back in the chat with the sharer; the chat is on the account's Chat, so You closes behind it.
    private func openChat(_ contact: Contact) {
        let ref = PersonChatRoute.ref(contact.contactId)
        if accounts.selection != ref { accounts.selection = ref }
        dismissModal()
    }

    @ViewBuilder private var paidRow: some View {
        let title = "\(InviteeCrew.possessive(owner)) Claude account"
        if let usage, !usage.isEmpty, usage.allSatisfy({ $0.limitCents != nil }) {
            let spent = Double(usage.reduce(0) { $0 + ($1.spentCents ?? 0) }) / 100
            let limit = Double(usage.reduce(0) { $0 + ($1.limitCents ?? 0) }) / 100
            PageMeterRow(title: title, value: "\(Spend.money(spent)) of \(Spend.money(limit))", fraction: limit > 0 ? spent / limit : 0, detail: "This month") {
                TileIcon(systemName: "sparkles")
            }
        } else if let usage {
            let spent = Double(usage.reduce(0) { $0 + ($1.spentCents ?? 0) }) / 100
            PageRow(title: title, subtitle: "\(Spend.money(spent)) this month") { TileIcon(systemName: "sparkles") }
        } else {
            PageRow(title: title, subtitle: "This month") { TileIcon(systemName: "sparkles") }
        }
    }

    /// Hidden outside the demo shots. Leave is meant to be its own member-side route that ends this person's membership
    /// (architect, L2175: `POST v1/computers/{id}/leave`, waiting on the Mac-side part). `revokeAccess` below only takes
    /// back this iPhone's grant, so it is not offered as Leave until that route exists.
    private var canLeave: Bool {
        #if DEBUG
        if DemoScreens.active { return true }
        #endif
        return false
    }

    private var leaveButton: some View {
        let name = InviteeCrew.possessive(owner)
        return PageEndButton("Leave \(name) agents", role: .destructive,
                             confirm: (title: "Leave \(name) agents?",
                                       message: "\(name) agents stop working for you here. The chat with \(owner) stays, and you can ask to be added again.",
                                       action: "Leave")) {
            guard !leaving else { return }
            leaving = true
            Task {
                await app.revokeAccess(sharer.computerId)
                leaving = false
                pop()
            }
        }
        .disabled(leaving)
    }

    private func agentName(_ id: String) -> String { bots.first { $0.hqAgent == id }?.name ?? id }

    private func startConnect(_ service: OwnService) {
        guard let own, let ownHost else { return }
        connecting = OwnAccountConnectModel(host: ownHost, service: service, agents: own.allowedAgents)
        showConnect = true
    }

    /// The accounts the guest connected on this computer; an older computer says nothing and the section stays out.
    private func loadAccounts() async {
        #if DEBUG
        if let demo = DemoScreens.ownAccountsModel { own = demo; return }
        #endif
        guard let client = store?.client else { return }
        ownHost = client
        let mine = OwnAccountsModel(host: client)
        await mine.load()
        own = mine.unsupported ? nil : mine
    }

    private func loadUsage() async {
        #if DEBUG
        if DemoScreens.active {
            usage = [.init(agent: "designer", name: "Designer", spentCents: 400, limitCents: 1000), .init(agent: "coder", name: "Coder", spentCents: 200, limitCents: 1000)]
            return
        }
        #endif
        guard let client = store?.client else { return }
        usage = try? await client.myUsage().agents
    }
}
