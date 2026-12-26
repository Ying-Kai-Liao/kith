import AuthenticationServices
import KithKit
import SwiftUI

/// Keys and accounts › one installed connector (GitHub, Notion, Linear): how it stands, the one button that fixes it,
/// who has it, and the way to delete its key or remove it. Pushed from the list or Keychain (Back names the page before),
/// or the root of a sheet (Close) when Installed opens it on this connector alone. A key's value is never here.
struct KeyConnectorPage: View {
    let keys: KeysStore
    let id: String
    let root: Bool
    let back: String
    @State private var disconnecting: Disconnect?
    @State private var replacing: InstalledConnector?
    @State private var removingBusy = false
    /// The text of the last failed remove, so only that error shows "Try again".
    @State private var removeFailed: String?
    @Environment(\.dismiss) private var pop
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(\.openURL) private var openURL

    private struct Disconnect: Identifiable {
        let connector: InstalledConnector
        let agent: String
        var id: String { connector.id + "/" + agent }
    }

    var body: some View {
        if let c = keys.connector(id) {
            page(c)
        } else {
            InnerPage("Key", root: root, back: back, thing: true) {
                TileIcon(systemName: "key", size: 64)
            } context: {
                EmptyView()
            } content: {
                PageEmptyLine("This connector is gone.")
            }
        }
    }

    /// Back from this page: the list it was pushed from, or closes the sheet it is the root of.
    private func leave() { if root { dismiss() } else { pop() } }

    private func page(_ c: InstalledConnector) -> some View {
        var shell = InnerPage(c.name, root: root, back: back, thing: true) {
            KeyConnectorLogo(connector: c, size: 64)
        } context: {
            PageStatus(stateLine(c), dot: c.needsSignIn || hasMissingKey(c) ? .attention : .ok)
        } content: {
            // The host sends no account name yet, so a lone key has no row of its own: the state line says it.
            if c.keyList.count > 1 {
                PageSection("Keys") {
                    PageGrid {
                        ForEach(c.keyList) { key in
                            PageRow(title: key.name, subtitle: key.op ? "From 1Password" : key.set ? "Set" : "Not set", warning: !key.set && !key.op) {
                                TileIcon(systemName: "key")
                            }
                        }
                    }
                }
            }
            PageSection("Who has it") {
                if let who = keys.available?.holders(of: c.id) {
                    if who.isEmpty { PageEmptyLine("No agent has it yet.") }
                    PageGrid {
                        ForEach(who, id: \.self) { agent in
                            PageRow(title: keys.displayName(agent), subtitle: "",
                                    trailing: keys.busy.contains(c.id + "/" + agent) ? .busy : .pill("Remove", action: { disconnecting = Disconnect(connector: c, agent: agent) })) {
                                KeyHolderFace(keys: keys, agent: agent)
                            }
                        }
                    }
                } else {
                    PageEmptyLine("Couldn't read who has it.")
                }
            }
            if let error = keys.changeError {
                // The remove's own failure can be tried again; another action's error keeps no retry here.
                PageErrorLine(error, retry: error == removeFailed ? { Task { await removeConnector(c) } } : nil)
            }
            ForEach(c.keyList.filter(\.set)) { key in
                let name = c.keyList.count == 1 ? "the key" : key.name
                PageEndButton("Delete \(name)", role: .destructive,
                              confirm: (title: "Delete \(name)?",
                                        message: "\(c.name) stops working until you add the key again. The agents that hold it keep it, but it has no value.",
                                        action: "Delete")) {
                    Task { await keys.clear(key: key.name, of: c.id) }
                }
                .disabled(keys.busy.contains(c.id + ":" + key.name))
            }
            if c.canSignOut {
                PageEndButton("Sign out",
                              confirm: (title: "Sign out of \(c.name)?", message: "Agents that have it can't use \(c.name) until you sign in again.", action: "Sign out")) {
                    Task { await keys.signOut(c.id) }
                }
                .disabled(keys.busy.contains(c.id + ":signout") || keys.store.isOffline)
            }
            PageEndButton("Remove \(c.name)", role: .destructive,
                          confirm: (title: "Remove \(c.name)?", message: c.keyList.isEmpty ? "Agents that have it lose it. The sign-in saved for it is deleted."
                                                                 : "Agents that have it lose it. The keys saved for it are deleted.", action: "Remove")) {
                Task { await removeConnector(c) }
            }
            .disabled(removingBusy || keys.store.isOffline)
        }
        if let actions = actions(c) { shell = shell.actions { actions } }
        return shell
            .kithSheet(item: $replacing) { ConnectorCredentialEditor(connector: $0) }
            .kithDialog("Remove from agent?", isPresented: Binding(get: { disconnecting != nil }, set: { if !$0 { disconnecting = nil } }),
                        message: disconnecting.map { "\(keys.displayName($0.agent)) stops using \($0.connector.name). It stays installed for your other agents." }) {
                guard let d = disconnecting else { return [] }
                return [DialogAction("Remove", destructive: true) { Task { await keys.disconnect(agent: d.agent, connector: d.connector.id) } }]
            }
    }

    /// Sign in and Replace key side by side; with only one of them, that one alone.
    private func actions(_ c: InstalledConnector) -> AnyView? {
        let offline = keys.store.isOffline
        let signingIn = keys.signingIn == c.id
        let clearing = c.keyList.contains { keys.busy.contains(c.id + ":" + $0.name) }
        let canReplace = !c.keyList.isEmpty
        if c.needsSignIn, canReplace {
            return AnyView(PagePillPair(primary: .init("Sign in") { if !signingIn, !offline { signIn(c) } },
                                        secondary: .init("Replace key") { if !clearing, !offline { replacing = c } }))
        }
        if c.needsSignIn {
            return AnyView(KeyPagePill(title: "Sign in", systemImage: nil, disabled: signingIn || offline) { signIn(c) })
        }
        if canReplace {
            return AnyView(KeyPagePill(title: "Replace key", systemImage: "arrow.uturn.backward", disabled: clearing || offline) { replacing = c })
        }
        return nil
    }

    private func signIn(_ c: InstalledConnector) {
        Task { await keys.signIn(c.id, webAuthenticationSession: webAuthenticationSession, openURL: openURL) }
    }

    private func hasMissingKey(_ c: InstalledConnector) -> Bool { c.keyList.contains { !$0.set && !$0.op } }

    private func stateLine(_ c: InstalledConnector) -> String {
        if c.needsSignIn { return "Signed out" }
        if hasMissingKey(c) { return "Key not set" }
        return c.isOAuth ? "Signed in" : "Key set"
    }

    private func removeConnector(_ c: InstalledConnector) async {
        guard !removingBusy else { return }
        removingBusy = true
        defer { removingBusy = false }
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
            removeFailed = keys.changeError
        }
    }
}
