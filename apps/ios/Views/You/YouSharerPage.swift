import KithKit
import KithUI
import SwiftUI

/// You › Kai: what one person shares with you. The agents and whose computer runs them, whose Claude account pays and
/// what it costs you, and a line that says the owner's keys and browsers are never yours.
struct YouSharerPage: View {
    let sharer: YouSharer
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismiss) private var pop
    @State private var usage: [HostContract.MyUsageAgent]?
    @State private var own: OwnAccountsModel?
    @State private var ownHost: (any OwnAccountsHost)?
    @State private var accountPage: OwnService?
    @State private var connecting: OwnAccountConnectModel?
    @State private var showConnect = false
    @State private var toast: String?

    private var store: BotStore? { accounts.store(for: sharer.computerId) }

    private var bots: [Bot] { store?.roster.filter { !$0.isGroup } ?? [] }

    private var owner: String { sharer.owner }

    /// "Kai's Studio Mac"; a computer already named after its owner ("Kai's Mac") is not given the name twice.
    private var runsOn: String {
        sharer.host.localizedCaseInsensitiveContains(owner) ? sharer.host : "\(InviteeCrew.possessive(owner)) \(sharer.host)"
    }

    var body: some View {
        PageScroll {
            IdentityHeader(name: owner) {
                PersonFace(name: owner, id: owner, size: 56)
            } context: {
                PageContextLine(bots.count == 1 ? "Shares 1 agent with you" : "Shares \(bots.count) agents with you")
            }

            PageSection("Agents") {
                PageGrid {
                    ForEach(bots) { bot in
                        PageRow(title: bot.name, subtitle: "Runs on \(runsOn)") {
                            CharacterAvatar(bot: bot, size: 46, animated: false)
                        }
                    }
                }
            }

            if let own {
                YourAccountsSection(model: own, owner: owner, name: agentName, open: { accountPage = $0 }, connect: startConnect(_:))
            }

            PageSection("Paid by") {
                PageGrid {
                    PageRow(title: "\(InviteeCrew.possessive(owner)) Claude account", subtitle: paidLine) { TileIcon(systemName: "sparkles") }
                }
                PageFooter("\(owner) pays for these agents and sets each one's monthly limit.")
            }

            PageSection("What \(InviteeCrew.possessive(owner)) agents can use") {
                PageGrid {
                    PageRow(title: "\(InviteeCrew.possessive(owner)) keys and browsers", subtitle: "Never yours") { TileIcon(systemName: "key") }
                }
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            ScreenHeader { BackButton { pop() } } title: { EmptyView() } trailing: { EmptyView() }
                .background(Palette.background)
        }
        .hidesSystemNavigationBar()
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

    /// "$6 of $20 this month" when every agent has a limit, else "$6 this month".
    private var paidLine: String {
        guard let usage else { return "This month" }
        let spent = Double(usage.reduce(0) { $0 + ($1.spentCents ?? 0) }) / 100
        if !usage.isEmpty, usage.allSatisfy({ $0.limitCents != nil }) {
            let limit = Double(usage.reduce(0) { $0 + ($1.limitCents ?? 0) }) / 100
            return "\(Spend.money(spent)) of \(Spend.money(limit)) this month"
        }
        return "\(Spend.money(spent)) this month"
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
