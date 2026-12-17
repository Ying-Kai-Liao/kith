import AuthenticationServices
import KithKit
import SwiftUI

/// Where the Keys and accounts page can go.
public enum KeysRoute: Hashable {
    /// A kith-auth service (one row, however many accounts).
    case service(String)
    /// An installed connector's keys.
    case connector(String)
    case onePassword
    case keychain
    /// A Claude or ChatGPT account the agents run on (`HarnessAccount.id`).
    case model(String)
}

/// You › Keys and accounts (v52, board v5): the keys the agents use, one row per service or connector with who holds it,
/// the model accounts and the password managers. The screen never shows or asks for a value except in the Replace sheet.
/// Pushed from You (`root: false`, Back "You") or the root of a sheet (Close); a row opens its page pushed onto it.
public struct KeysAndAccountsView: View {
    let keys: KeysStore
    let hostName: String
    let root: Bool
    let back: String
    @State private var route: KeysRoute?
    @State private var composio = false
    @State private var adding = false
    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(\.openURL) private var openURL
    /// Opened on one connector from Installed: that connector's page is the sheet's root, not this list.
    private let standalone: Bool
    /// Demo shots only: open scrolled to Password managers, which sits below the fold.
    private let scrollToManagers: Bool

    public init(keys: KeysStore, hostName: String, route: KeysRoute? = nil, standalone: Bool = false, scrollToManagers: Bool = false,
                root: Bool = true, back: String = "You") {
        self.keys = keys
        self.hostName = hostName
        self.standalone = standalone
        self.scrollToManagers = scrollToManagers
        self.root = root
        self.back = back
        _route = State(initialValue: route)
    }

    public var body: some View {
        Group {
            if standalone, let route {
                KeysDestination(route: route, keys: keys, hostName: hostName, back: "Keys and accounts", root: true)
            } else if root {
                NavigationStack { page }
            } else {
                page
            }
        }
        .background(Palette.background)
        .environment(keys.store)
        .task { await keys.load() }
        .kithSheet(isPresented: $composio) {
            ComposioKeySheet(status: keys.composio) { keys.composio = $0 }
        }
        // A new key arrives with the connector that asks for it, so the "+" opens Extensions.
        .kithSheet(isPresented: $adding) { MarketplaceView().environment(keys.store) }
    }

    // MARK: the page

    private var page: some View {
        ScrollViewReader { proxy in
            list
                .task(id: keys.loaded) {
                    guard scrollToManagers, keys.loaded else { return }
                    try? await Task.sleep(nanoseconds: 300_000_000)
                    proxy.scrollTo("password-managers", anchor: .top)
                }
        }
        .navigationDestination(item: $route) { route in
            KeysDestination(route: route, keys: keys, hostName: hostName, back: "Keys and accounts", root: false)
        }
    }

    private var list: some View {
        var shell = InnerPage("Keys and accounts", root: root, back: back, create: (label: "Add a connector", action: { adding = true })) {
            TileIcon(systemName: "key", size: 36)
        } context: {
            PageContextLine(hostName)
        } content: {
            sections
        }
        let signedOut = keys.connectorRows.filter(\.needsSignIn)
        if keys.loaded, keyRowCount > 0 {
            shell = shell.summary { summary(signedOut: signedOut.count) }
        }
        if keys.loaded, let first = signedOut.first {
            shell = shell.alert { signedOutAlert(first) }
        }
        return shell.refreshable { await keys.load() }
    }

    private func summary(signedOut: Int) -> some View {
        SummaryRow(primary: "\(keyRowCount) \(keyRowCount == 1 ? "service" : "services")",
                   warning: signedOut == 0 ? nil : "\(signedOut) signed out") {
            ForEach(summaryFaces) { face in
                switch face {
                case .connector(let c): KeyConnectorLogo(connector: c, size: 26)
                case .service(let service):
                    ServiceLogo(website: nil, site: KeysStore.serviceSite(service), name: KeysStore.serviceName(service), size: 26)
                }
            }
        }
    }

    private enum SummaryFace: Identifiable {
        case connector(InstalledConnector)
        case service(String)

        var id: String {
            switch self {
            case .connector(let c): "c:" + c.id
            case .service(let s): "s:" + s
            }
        }
    }

    /// The first three rows' logos, in the order the Services section lists them.
    private var summaryFaces: [SummaryFace] {
        let all = keys.connectorRows.map(SummaryFace.connector) + keys.groups.map { SummaryFace.service($0.service) }
        return Array(all.prefix(3))
    }

    /// The signed-out connector that needs you, with the one button that fixes it. Others show in the list.
    private func signedOutAlert(_ c: InstalledConnector) -> some View {
        let who = keys.holders(of: c.id) ?? []
        return PageAlert(title: "\(c.name) signed out",
                         detail: who.isEmpty ? "Agents can't use it until you sign in." : "\(Self.names(who)) can't use it until you sign in.",
                         action: .init("Sign in") {
                             guard !keys.store.isOffline else { return }
                             Task { await keys.signIn(c.id, webAuthenticationSession: webAuthenticationSession, openURL: openURL) }
                         })
    }

    /// "coder", "coder and personal", "coder, designer and personal".
    static func names(_ list: [String]) -> String {
        guard list.count > 1, let last = list.last else { return list.first ?? "" }
        return list.dropLast().joined(separator: ", ") + " and " + last
    }

    @ViewBuilder private var sections: some View {
        if !keys.loaded {
            PageSection("Model accounts") { PageSkeleton(rows: 2) }
            PageSection("Services") { PageSkeleton(rows: 4) }
        } else if keys.error != nil, keys.keys.isEmpty {
            // The read failed and there is no older list to show: say so and offer the retry.
            PageErrorState("Couldn't reach \(hostName).") { Task { await keys.load() } }
        } else {
            // With an older list to show, one line says it may be old.
            if let error = keys.error { PageErrorLine("Couldn't reach \(hostName): \(error) This list may be old.") }
            if let accounts = keys.modelAccounts, !accounts.isEmpty {
                PageSection("Model accounts", accessory: {
                    if keys.crossHarness != nil, let first = accounts.first {
                        Button { route = .model(first.id) } label: {
                            Text("When one is full").font(.subheadline.weight(.medium)).foregroundStyle(Palette.secondary)
                        }
                        .buttonStyle(PressScale())
                    }
                }) {
                    PageGrid {
                        ForEach(accounts) { account in
                            PageRow(title: Self.modelName(account), subtitle: Self.modelLine(account), trailing: .chevron,
                                    warning: account.status == .signedOut, open: { route = .model(account.id) }) {
                                ModelTile(account: account, size: 46)
                            }
                        }
                    }
                }
            }
            PageSection("Services", accessory: { if keyRowCount > 0 { PageSectionCount(text: "\(keyRowCount)") } }) {
                if keyRowCount == 0 {
                    PageEmptyLine("No keys yet.", hint: "An agent asks you when it needs one.")
                } else {
                    PageGrid {
                        // A signed-out connector first: it is the one that needs you.
                        ForEach(keys.connectorRows) { c in
                            PageRow(title: c.name, subtitle: connectorLine(c), trailing: .chevron, warning: c.needsSignIn, open: { route = .connector(c.id) }) {
                                KeyConnectorLogo(connector: c, size: 46)
                            }
                        }
                        ForEach(keys.groups, id: \.service) { group in
                            PageRow(title: KeysStore.serviceName(group.service), subtitle: serviceLine(group.keys), trailing: .chevron,
                                    open: { route = .service(group.service) }) {
                                ServiceLogo(website: nil, site: KeysStore.serviceSite(group.service), name: KeysStore.serviceName(group.service))
                            }
                        }
                        if keys.composio?.configured == true {
                            // Composio's one key serves every app; Kith itself holds it, no agent does.
                            PageRow(title: "Composio", subtitle: composioLine, trailing: .chevron, open: { composio = true }) {
                                TileIcon(systemName: "square.grid.3x3")
                            }
                        }
                    }
                }
            }
            // Browser profiles (B5, B6) wait for a host read that lists them.
            PageSection("Password managers") {
                PageGrid {
                    PageRow(title: "Keychain", subtitle: keychainLine, trailing: .chevron, open: { route = .keychain }) {
                        TileIcon(systemName: "key")
                    }
                    PageRow(title: "1Password", subtitle: onePasswordLine, trailing: .chevron, open: { route = .onePassword }) {
                        ServiceLogo(website: nil, site: "1password.com", name: "1Password")
                    }
                }
            }
            .id("password-managers")
            PageFooter("Agents use keys without seeing them.") // pronoun-ok: about keys
        }
    }

    private var keyRowCount: Int {
        keys.groups.count + keys.connectorRows.count + (keys.composio?.configured == true ? 1 : 0)
    }

    /// "3 apps connected"; a signed-out app isn't connected.
    private var composioLine: String {
        let n = keys.store.installedConnectors.filter { $0.kind == "composio" && !$0.needsSignIn }.count
        return n == 0 ? "No apps connected" : "\(n) \(n == 1 ? "app" : "apps") connected"
    }

    private var keychainLine: String {
        let n = keys.keychainEntries.count
        return n == 0 ? "No keys yet" : "\(n) \(n == 1 ? "key" : "keys")"
    }

    private var onePasswordLine: String {
        guard keys.onePassword == true else { return "Not connected" }
        let n = keys.onePasswordKeyCount
        return n == 0 ? "Connected" : "Connected · \(n) \(n == 1 ? "key" : "keys")"
    }

    private func connectorLine(_ c: InstalledConnector) -> String {
        guard c.needsSignIn else { return keys.line(for: c.id) }
        let who = keys.holders(of: c.id) ?? []
        return who.isEmpty ? "Signed out" : "Signed out · " + who.joined(separator: ", ")
    }

    /// What the plan is called in the app: Codex is signed in with a ChatGPT plan.
    static func modelName(_ a: HarnessAccount) -> String {
        let base = a.harness == "codex" ? "ChatGPT" : a.harness == "claude" ? "Claude" : a.harness.capitalized
        return a.account.isEmpty ? base : "\(base) · \(a.account)"
    }

    /// One short line: the problem, else the week's use (the host sends no plan name), else what it is for.
    static func modelLine(_ a: HarnessAccount) -> String {
        switch a.status {
        case .signedOut: return "Signed out"
        case .out: return a.state()
        default: break
        }
        if let week = a.windows.first(where: { $0.name == "seven_day" })?.percent {
            return "\(Int(week.rounded()))% of this week used"
        }
        return a.harness == "codex" ? "For Codex" : "Ready"
    }

    private func serviceLine(_ accounts: [KeyRecord]) -> String {
        // Accounts only: a count and a list overflow one line on a phone.
        if accounts.count > 1 { return accounts.map(\.account).joined(separator: ", ") }
        let who = (accounts.first?.agents ?? []).map(keys.displayName)
        return who.isEmpty ? "Not in use" : who.joined(separator: ", ")
    }
}

/// One page of the Keys stack. The list pushes it; Keychain pushes it too, so `back` names whichever came before.
struct KeysDestination: View {
    let route: KeysRoute
    let keys: KeysStore
    let hostName: String
    let back: String
    /// The page is the root of a sheet (opened on one connector from Installed): Close instead of Back.
    let root: Bool

    var body: some View {
        switch route {
        case .service(let service): KeyServicePage(keys: keys, service: service, back: back)
        case .connector(let id): KeyConnectorPage(keys: keys, id: id, root: root, back: back)
        case .keychain: KeychainDetail(keys: keys, hostName: hostName, back: back)
        case .onePassword: OnePasswordView(keys: keys, back: back)
        case .model(let id): ModelAccountPage(keys: keys, id: id, back: back)
        }
    }
}

/// An installed connector's logo: Composio apps carry their own, the rest come from the registry's site.
struct KeyConnectorLogo: View {
    let connector: InstalledConnector
    var size: CGFloat = 46

    var body: some View {
        if connector.kind == "composio" {
            AppLogo(url: connector.logo, name: connector.name, size: size)
        } else {
            ServiceLogo(website: nil, name: connector.name, registryName: connector.registryName, size: size)
        }
    }
}

/// v52 shows the agent's face; a holder with no bot here gets a plain tile.
struct KeyHolderFace: View {
    let keys: KeysStore
    let agent: String

    var body: some View {
        if let bot = keys.store.bots.values.first(where: { $0.hqAgent == agent }) {
            CharacterAvatar(bot: bot, size: 46, animated: false)
        } else {
            TileIcon(systemName: "person")
        }
    }
}

/// The page's one action pill, full width and ink like the first of a `PagePillPair` (a page with one action).
struct KeyPagePill: View {
    let title: String
    let systemImage: String?
    var disabled = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                if let systemImage { Image(systemName: systemImage).font(.system(size: 14, weight: .semibold)) }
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
        .disabled(disabled)
        .opacity(disabled ? 0.4 : 1)
    }
}

extension KeysStore {
    /// Keys that come from 1Password, one per connector key that points at it.
    var onePasswordKeys: [(connector: InstalledConnector, key: ConnectorKey)] {
        connectorRows.flatMap { c in c.keyList.filter(\.op).map { (c, $0) } }
    }

    var onePasswordKeyCount: Int { onePasswordKeys.count }
}
