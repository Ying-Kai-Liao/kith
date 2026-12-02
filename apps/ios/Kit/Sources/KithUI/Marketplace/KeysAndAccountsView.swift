import KithKit
import SwiftUI

/// Where the Keys and accounts page can go.
public enum KeysRoute: Hashable {
    /// A kith-auth service (one row, however many accounts).
    case service(String)
    /// An installed connector's keys.
    case connector(String)
    case onePassword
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
    @Environment(\.dismissModal) private var dismiss

    public init(keys: KeysStore, hostName: String, route: KeysRoute? = nil) {
        self.keys = keys
        self.hostName = hostName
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
        .kithDialog("Delete \(deleting?.key ?? "the key")?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                    message: deleting.map { "\($0.connector.name) stops working until you add the key again. The agents that hold it keep it, but it has no value." }) {
            guard let d = deleting else { return [] }
            return [DialogAction("Delete", destructive: true) { Task { await keys.clear(key: d.key, of: d.connector.id) } }]
        }
    }

    private func go(_ next: KeysRoute?) { withAnimation(Motion.layout) { route = next } }

    // MARK: the page

    private var page: some View {
        VStack(spacing: 0) {
            PageScroll {
                // Same header as Extensions: title, the Mac's name, the close button alone top-right.
                IdentityHeader(name: "Keys and accounts") {
                    ComputerBadge(keys.store.computer, size: 32)
                } context: {
                    PageContextLine(hostName)
                }
                if let error = keys.error { PageErrorLine("Couldn't reach \(hostName): \(error)" + (keys.loaded && !keys.keys.isEmpty ? " This list may be old." : "")) }
                PageSection("Keys") {
                    if !keys.loaded {
                        PageSkeleton(rows: 3)
                    } else if keyRowCount == 0 {
                        PageEmptyLine("No keys yet.")
                    } else {
                        PageGrid {
                            ForEach(keys.groups, id: \.service) { group in
                                PageRow(title: KeysStore.serviceName(group.service), subtitle: serviceLine(group.keys), trailing: .chevron,
                                        open: { go(.service(group.service)) }) {
                                    ServiceLogo(website: nil, site: KeysStore.serviceSite(group.service), name: KeysStore.serviceName(group.service))
                                }
                            }
                            ForEach(keys.connectorRows) { c in
                                PageRow(title: c.name, subtitle: keys.line(for: c.id), trailing: .chevron, open: { go(.connector(c.id)) }) {
                                    ServiceLogo(website: nil, name: c.name, registryName: c.registryName)
                                }
                            }
                            if keys.composio?.configured == true {
                                // Composio's one key serves every app; Kith itself holds it, no agent does.
                                PageRow(title: "Composio", subtitle: "Kith only", trailing: .chevron, open: { composio = true }) {
                                    TileIcon(systemName: "square.grid.3x3")
                                }
                            }
                        }
                    }
                }
                // v52: one row, "Password managers · 1Password".
                PageGrid {
                    PageRow(title: "Password managers", subtitle: "",
                            trailing: .text(keys.onePassword == true ? "1Password" : "Not connected"), open: { go(.onePassword) }) {
                        TileIcon(systemName: "lock.shield")
                    }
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
        case .onePassword: OnePasswordView(back: { go(nil) }) { keys.onePassword = $0 }
        }
    }

    private func subpage<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton { go(nil) }.keyboardShortcut(.cancelAction)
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
            subpage(c.name) {
                PageSection("Keys") {
                    PageGrid {
                        ForEach(c.keyList) { key in
                            PageRow(title: key.name, subtitle: key.op ? "1Password" : key.set ? "Set" : "Not set",
                                    trailing: .text(key.set ? "Set" : "Not set")) { TileIcon(systemName: "key") }
                        }
                    }
                    PageEmptyLine("Values stay on \(hostName) and are never shown.")
                }
                PageSection("Who holds it") {
                    if let who = keys.available?.holders(of: c.id) {
                        if who.isEmpty { PageEmptyLine("No agent uses it yet.") }
                        PageGrid {
                            ForEach(who, id: \.self) { agent in
                                PageRow(title: agent, subtitle: "When you allow a task",
                                        trailing: keys.busy.contains(c.id + "/" + agent) ? .busy : .text("Remove"),
                                        open: { disconnecting = Disconnect(connector: c, agent: agent) }) { face(agent) }
                            }
                        }
                    } else {
                        PageEmptyLine("Couldn't read who holds it.")
                    }
                }
                    PageGrid {
                        KeyActionRow(title: "Replace the key", systemImage: "arrow.uturn.backward", disabled: clearing || keys.store.isOffline) {
                            replacing = c
                        }
                        ForEach(c.keyList.filter(\.set)) { key in
                            KeyActionRow(title: c.keyList.count == 1 ? "Delete" : "Delete \(key.name)", systemImage: "xmark",
                                         destructive: true, disabled: keys.busy.contains(c.id + ":" + key.name)) {
                                deleting = KeyDelete(connector: c, key: key.name)
                            }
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
    let systemImage: String
    var destructive = false
    var disabled = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Image(systemName: systemImage).frame(width: 46, height: 46).foregroundStyle(destructive ? Palette.danger : Palette.text)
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
