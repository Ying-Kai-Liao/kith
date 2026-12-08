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
}

/// You › Keys and accounts (v52): the keys the agents use, one row per service or connector with who holds it,
/// and the password managers. The screen never shows or asks for a value except in the Replace sheet.
public struct KeysAndAccountsView: View {
    let keys: KeysStore
    let hostName: String
    @State private var route: KeysRoute?
    @State private var removing: KeyRemoval?
    @State private var disconnecting: Disconnect?
    @State private var deleting: KeyDelete?
    @State private var replacing: InstalledConnector?
    @State private var composio = false
    @State private var removingConnector: InstalledConnector?
    @State private var signingIn: String?
    @State private var removingConnectorBusy = false
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(\.openURL) private var openURL
    /// Opened on one connector from Installed: Back closes the sheet instead of showing the whole page.
    private let standalone: Bool
    /// Demo shots only: open scrolled to Password managers, which sits below the fold.
    private let scrollToManagers: Bool

    public init(keys: KeysStore, hostName: String, route: KeysRoute? = nil, standalone: Bool = false, scrollToManagers: Bool = false) {
        self.keys = keys
        self.hostName = hostName
        self.standalone = standalone
        self.scrollToManagers = scrollToManagers
        _route = State(initialValue: route)
    }

    private struct KeyRemoval: Identifiable {
        let key: KeyRecord
        let agent: String
        var id: String { key.profile + "/" + agent }
    }

    private struct Disconnect: Identifiable {
        let connector: InstalledConnector
        let agent: String
        var id: String { connector.id + "/" + agent }
    }

    private struct KeyDelete: Identifiable {
        let connector: InstalledConnector
        let key: String
        var id: String { connector.id + ":" + key }
    }

    public var body: some View {
        ZStack {
            if let route {
                detail(route).transition(.move(edge: .trailing).combined(with: .opacity))
            } else {
                page.transition(.move(edge: .leading).combined(with: .opacity))
            }
        }
        .background(Palette.background)
        .environment(keys.store)
        .task { await keys.load() }
        .kithSheet(item: $replacing) { ConnectorCredentialEditor(connector: $0) }
        .kithSheet(isPresented: $composio) {
            ComposioKeySheet(status: keys.composio) { keys.composio = $0 }
        }
        .kithDialog("Remove access?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                    message: removing.map { "\(keys.displayName($0.agent)) can no longer use the \($0.key.service) key \($0.key.account). The key stays on \(hostName)." }) {
            guard let removal = removing else { return [] }
            return [DialogAction("Remove access", destructive: true) { Task { await keys.remove(agent: removal.agent, from: removal.key) } }]
        }
        .kithDialog("Remove from agent?", isPresented: Binding(get: { disconnecting != nil }, set: { if !$0 { disconnecting = nil } }),
                    message: disconnecting.map { "\(keys.displayName($0.agent)) stops using \($0.connector.name). It stays installed for your other agents." }) {
            guard let d = disconnecting else { return [] }
            return [DialogAction("Remove", destructive: true) { Task { await keys.disconnect(agent: d.agent, connector: d.connector.id) } }]
        }
        .kithDialog("Remove \(removingConnector?.name ?? "connector")?", isPresented: Binding(get: { removingConnector != nil }, set: { if !$0 { removingConnector = nil } }),
                    message: "Agents that have it lose it. The keys saved for it are deleted.") {
            guard let c = removingConnector else { return [] }
            return [DialogAction("Remove", destructive: true) { Task { await removeConnector(c) } }]
        }
        .kithDialog("Delete \(deleting?.key ?? "the key")?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                    message: deleting.map { "\($0.connector.name) stops working until you add the key again. The agents that hold it keep it, but it has no value." }) {
            guard let d = deleting else { return [] }
            return [DialogAction("Delete", destructive: true) { Task { await keys.clear(key: d.key, of: d.connector.id) } }]
        }
    }

    private func go(_ next: KeysRoute?) { withAnimation(Motion.layout) { route = next } }

    // MARK: the page

    private var page: some View {
        ScrollViewReader { proxy in
            pageBody
                .task(id: keys.loaded) {
                    guard scrollToManagers, keys.loaded else { return }
                    try? await Task.sleep(nanoseconds: 300_000_000)
                    proxy.scrollTo("password-managers", anchor: .top)
                }
        }
    }

    private var pageBody: some View {
        VStack(spacing: 0) {
            PageScroll {
                // Same header as Extensions: title, the Mac's name, the close button alone top-right.
                IdentityHeader(name: "Keys and accounts") {
                    ComputerBadge(keys.store.computer, size: 32)
                } context: {
                    PageContextLine(hostName)
                }
                // With no older list to show, the Try again block below says it once.
                if let error = keys.error, !(keys.loaded && keys.keys.isEmpty) { PageErrorLine("Couldn't reach \(hostName): \(error)" + (keys.loaded && !keys.keys.isEmpty ? " This list may be old." : "")) }
                if !keys.loaded {
                    PageSection("Services") { PageSkeleton(rows: 3) }
                } else if keys.error != nil, keys.keys.isEmpty {
                    // The read failed and there is no older list to show: say so and offer the retry.
                    PageSection("Services") {
                        PageEmptyLine("Couldn't read keys on \(hostName).")
                        Button { Task { await keys.load() } } label: {
                            Text(keys.loading ? "Trying again" : "Try again").font(.body.weight(.medium)).foregroundStyle(Palette.text)
                                .frame(maxWidth: .infinity, minHeight: 46).contentShape(Rectangle())
                        }
                        .buttonStyle(PageRowPressStyle())
                        .disabled(keys.loading)
                    }
                } else {
                    if let accounts = keys.modelAccounts, !accounts.isEmpty {
                        PageSection("Model accounts") {
                            PageGrid {
                                ForEach(accounts) { account in
                                    PageRow(title: Self.modelName(account), subtitle: Self.modelLine(account)) {
                                        modelTile(account)
                                    }
                                }
                            }
                        }
                    }
                    PageSection("Services", accessory: { if keyRowCount > 0 { PageSectionCount(text: "\(keyRowCount)") } }) {
                        if keyRowCount == 0 {
                            PageEmptyLine("No keys yet. An agent asks you when it needs one.")
                        } else {
                            PageGrid {
                                // A signed-out connector first: it is the one that needs you.
                                ForEach(keys.connectorRows) { c in
                                    PageRow(title: c.name, subtitle: connectorLine(c), trailing: .chevron, warning: c.needsSignIn, open: { go(.connector(c.id)) }) {
                                        connectorLogo(c)
                                    }
                                }
                                ForEach(keys.groups, id: \.service) { group in
                                    PageRow(title: KeysStore.serviceName(group.service), subtitle: serviceLine(group.keys), trailing: .chevron,
                                            open: { go(.service(group.service)) }) {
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
                            PageRow(title: "Keychain", subtitle: keychainLine, trailing: .chevron, open: { go(.keychain) }) {
                                TileIcon(systemName: "key")
                            }
                            PageRow(title: "1Password", subtitle: onePasswordLine, trailing: .chevron, open: { go(.onePassword) }) {
                                TileIcon(systemName: "lock.shield")
                            }
                        }
                        PageEmptyLine("Every key is kept in one of these. Agents use keys without ever seeing the values.")
                    }
                    .id("password-managers")
                }
            }
            .refreshable { await keys.load() }
            .overlay(alignment: .topTrailing) {
                IconButton("Close", systemImage: "xmark") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                    .padding(8)
            }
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

    /// No count while the keys could not be read: "No keys yet" would be wrong.
    private var keychainLine: String {
        if keys.error != nil && keys.keys.isEmpty { return "On \(hostName)" }
        let n = keys.keychainEntries.count
        return "On \(hostName) · " + (n == 0 ? "No keys yet" : "\(n) \(n == 1 ? "key" : "keys")")
    }

    private var onePasswordLine: String {
        guard keys.onePassword == true else { return "Not connected" }
        let n = keys.connectorRows.reduce(0) { $0 + $1.keyList.filter(\.op).count }
        return n == 0 ? "Connected" : "Connected · \(n) \(n == 1 ? "key comes" : "keys come") from it"
    }

    /// A letter tile: "C" on coral for Claude, "X" on ink for ChatGPT.
    @ViewBuilder private func modelTile(_ a: HarnessAccount) -> some View {
        let codex = a.harness == "codex"
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        Text(codex ? "X" : Self.modelName(a).prefix(1).uppercased())
            .font(.system(size: 18, weight: .semibold, design: .rounded))
            .foregroundStyle(codex ? Color.white : Color(hex: 0xC4552D))
            .frame(width: 46, height: 46)
            .background(codex ? AnyShapeStyle(Color(hex: 0x1F1F23)) : AnyShapeStyle(Color(hex: 0xC4552D).opacity(0.16)), in: shape)
    }

    private func connectorLine(_ c: InstalledConnector) -> String {
        c.needsSignIn ? "Signed out" : keys.line(for: c.id)
    }

    @ViewBuilder private func connectorLogo(_ c: InstalledConnector, size: CGFloat = 46) -> some View {
        if c.kind == "composio" {
            AppLogo(url: c.logo, name: c.name, size: size)
        } else {
            ServiceLogo(website: nil, name: c.name, registryName: c.registryName, size: size)
        }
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

    private func removeConnector(_ c: InstalledConnector) async {
        guard !removingConnectorBusy else { return }
        removingConnectorBusy = true
        defer { removingConnectorBusy = false }
        #if DEBUG
        if DemoScreens.active {
            keys.store.installedConnectors.removeAll { $0.id == c.id }
            leave()
            return
        }
        #endif
        do {
            try await keys.store.removeConnector(c.id)
            await keys.load()
            leave()
        } catch {
            keys.changeError = error.localizedDescription
        }
    }

    private func signIn(_ id: String) {
        guard signingIn == nil else { return }
        signingIn = id
        keys.changeError = nil
        Task {
            do {
                try await ConnectorSignInFlow(model: keys.store, webAuthenticationSession: webAuthenticationSession, openURL: openURL).signIn(id)
                await keys.load()
            } catch {
                keys.changeError = error.localizedDescription
            }
            signingIn = nil
        }
    }

    /// Back from a connector's page: the list, or closes the sheet when it was opened on this connector alone.
    private func leave() { if standalone { dismiss() } else { go(nil) } }

    /// v52 shows the agent's face; a holder with no bot here gets a plain tile.
    @ViewBuilder private func face(_ agent: String) -> some View {
        if let bot = keys.store.bots.values.first(where: { $0.hqAgent == agent }) {
            CharacterAvatar(bot: bot, size: 46, animated: false)
        } else {
            TileIcon(systemName: "person")
        }
    }

    private func serviceLine(_ accounts: [KeyRecord]) -> String {
        // Accounts only: a count and a list overflow one line on a phone.
        if accounts.count > 1 { return accounts.map(\.account).joined(separator: ", ") }
        // v52 writes the agents' own ids, comma separated.
        let who = accounts.first?.agents ?? []
        return who.isEmpty ? "Not in use" : who.joined(separator: ", ")
    }

    // MARK: details

    @ViewBuilder private func detail(_ route: KeysRoute) -> some View {
        switch route {
        case .service(let service): serviceDetail(service)
        case .connector(let id): connectorDetail(id)
        case .keychain: KeychainDetail(keys: keys, hostName: hostName, go: go, back: { leave() })
        case .onePassword: OnePasswordView(back: { go(nil) }) { keys.onePassword = $0 }
        }
    }

    private func subpage<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton { leave() }.keyboardShortcut(.cancelAction)
            } title: {
                Text(title).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            } trailing: {
                EmptyView()
            }
            PageScroll { content() }
        }
    }

    private func serviceDetail(_ service: String) -> some View {
        let accounts = keys.groups.first { $0.service == service }?.keys ?? []
        return subpage(KeysStore.serviceName(service)) {
            if accounts.isEmpty { PageEmptyLine("This key is gone.") }
            ForEach(accounts) { key in
                PageSection(accounts.count > 1 ? key.account : "Who holds it") {
                    if accounts.count > 1 { PageEmptyLine(lastUsed(key)) }
                    if key.agents.isEmpty { PageEmptyLine("No agent has it.") }
                    PageGrid {
                        ForEach(key.agents, id: \.self) { agent in
                            PageRow(title: agent, subtitle: "When you allow a task",
                                    trailing: keys.removing.contains(key.profile + "/" + agent) ? .busy : .text("Remove"),
                                    open: { removing = KeyRemoval(key: key, agent: agent) }) { face(agent) }
                        }
                    }
                    if accounts.count == 1 { PageEmptyLine(lastUsed(key)) }
                }
            }
        }
    }

    @ViewBuilder private func connectorDetail(_ id: String) -> some View {
        if let c = keys.connector(id) {
            let clearing = c.keyList.contains { keys.busy.contains(c.id + ":" + $0.name) }
            subpage("") {
                IdentityHeader(name: c.name) {
                    connectorLogo(c, size: 64)
                } context: {
                    if let site = ServiceLogo(website: nil, name: c.name, registryName: c.registryName).domain, let url = URL(string: "https://" + site) {
                        Button { openURL(url) } label: {
                            HStack(spacing: 4) {
                                Text(site).lineLimit(1)
                                Image(systemName: "arrow.up.right").font(.caption2.weight(.semibold))
                            }
                            .font(.subheadline).foregroundStyle(Palette.secondary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Open \(site)")
                    }
                }
                if c.needsSignIn {
                    // The problem first, with the one button that fixes it.
                    HStack(spacing: 12) {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.warning)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Signed out").font(.body.weight(.medium)).foregroundStyle(Palette.text)
                            Text("Agents can't use it until you sign in.").font(.subheadline).foregroundStyle(Palette.secondary)
                        }
                        Spacer(minLength: 8)
                        FixPill(label: "Sign in", busy: signingIn == c.id || keys.store.isOffline) { signIn(c.id) }
                    }
                    .padding(14)
                    .background(Palette.warning.opacity(0.12), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                }
                if !c.keyList.isEmpty {
                    PageSection("Accounts") {
                        PageGrid {
                            // The host sends no account name yet, so a lone key is just "Key"; the state shows once.
                            ForEach(c.keyList) { key in
                                PageRow(title: c.keyList.count == 1 ? "Key" : key.name, subtitle: key.op ? "From 1Password" : key.set ? "Set" : "Not set") {
                                    TileIcon(systemName: "key")
                                }
                            }
                        }
                        PageEmptyLine("Values stay on \(hostName) and are never shown.")
                    }
                }
                PageSection("Who has it") {
                    if let who = keys.available?.holders(of: c.id) {
                        if who.isEmpty { PageEmptyLine("No agent has it yet.") }
                        PageGrid {
                            ForEach(who, id: \.self) { agent in
                                PageRow(title: agent, subtitle: who.count > 1 ? "When you allow a task" : "",
                                        trailing: keys.busy.contains(c.id + "/" + agent) ? .busy : .pill("Remove", action: { disconnecting = Disconnect(connector: c, agent: agent) })) { face(agent) }
                            }
                        }
                    } else {
                        PageEmptyLine("Couldn't read who has it.")
                    }
                }
                PageGrid {
                    if !c.keyList.isEmpty {
                        KeyActionRow(title: "Replace the key", systemImage: "arrow.uturn.backward", disabled: clearing || keys.store.isOffline) {
                            replacing = c
                        }
                        ForEach(c.keyList.filter(\.set)) { key in
                            KeyActionRow(title: c.keyList.count == 1 ? "Delete the key" : "Delete \(key.name)", systemImage: "xmark",
                                         destructive: true, disabled: keys.busy.contains(c.id + ":" + key.name)) {
                                deleting = KeyDelete(connector: c, key: key.name)
                            }
                        }
                    }
                    KeyActionRow(title: "Remove \(c.name)", systemImage: nil, destructive: true,
                                 disabled: removingConnectorBusy || keys.store.isOffline) {
                        removingConnector = c
                    }
                }
                if let error = keys.changeError { PageErrorLine(error) }
            }
        } else {
            subpage("Key") { PageEmptyLine("This connector is gone.") }
        }
    }

    private func lastUsed(_ key: KeyRecord) -> String {
        guard let date = key.lastUsedDate else { return "Never used" }
        return "Last used " + RelativeTime.day(date)
    }
}

/// A row that does something: Replace the key, Delete. Destructive ones read in the danger colour.
private struct KeyActionRow: View {
    let title: String
    let systemImage: String?
    var destructive = false
    var disabled = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                if let systemImage {
                    Image(systemName: systemImage).frame(width: 46, height: 46).foregroundStyle(destructive ? Palette.danger : Palette.text)
                }
                Text(title).font(.body.weight(.medium)).foregroundStyle(destructive ? Palette.danger : Palette.text)
                Spacer(minLength: 8)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(PageRowPressStyle())
        .disabled(disabled)
        .opacity(disabled ? 0.4 : 1)
    }
}
