import KithKit
import SwiftUI

/// Password managers › 1Password: the service account token that lets `op://` references in a connector's keys resolve,
/// and the keys that come from it. The host sends which keys use 1Password but not the `op://` path, so a row names the
/// connector and its key, not the path. The token is typed in a sheet (a task that ends); this page never shows it.
struct OnePasswordView: View {
    let keys: KeysStore
    let back: String
    @State private var entering = false
    @State private var disconnecting = false
    @State private var opened: KeysRoute?
    @State private var busy = false
    @State private var error: String?

    private var connected: Bool? { keys.onePassword }

    private var shell: some View {
        var page = InnerPage("1Password", back: back, thing: true) {
            ServiceLogo(website: nil, site: "1password.com", name: "1Password", size: 64)
        } context: {
            if let connected {
                PageStatus(statusLine(connected), dot: connected ? .ok : .off)
            }
        } content: {
            content
        }
        if let connected {
            page = page.actions { pills(connected) }
        }
        return page
    }

    var body: some View {
        shell
            .task { await read() }
            .kithSheet(isPresented: $entering) { OnePasswordTokenSheet(keys: keys) }
            .kithDialog("Disconnect 1Password?", isPresented: $disconnecting,
                        message: "Keys that come from it stop working until you connect it again.") {
                [DialogAction("Disconnect", destructive: true) { Task { await save("") } }]
            }
            .navigationDestination(item: $opened) { route in
                KeysDestination(route: route, keys: keys, hostName: keys.store.hostName, back: "1Password", root: false)
            }
    }

    private func statusLine(_ connected: Bool) -> String {
        guard connected else { return "Not connected" }
        let n = keys.onePasswordKeyCount
        return n == 0 ? "Connected" : "Connected · \(n) \(n == 1 ? "key" : "keys")"
    }

    @ViewBuilder private func pills(_ connected: Bool) -> some View {
        if connected {
            PagePillPair(primary: .init("Replace token", systemImage: "arrow.triangle.2.circlepath") { if !busy { entering = true } },
                         secondary: .init("Disconnect", systemImage: "xmark.circle") { if !busy { disconnecting = true } })
        } else {
            KeyPagePill(title: "Connect", systemImage: "link", disabled: busy || keys.store.isOffline) { entering = true }
        }
    }

    @ViewBuilder private var content: some View {
        if let connected {
            if connected {
                let rows = keys.onePasswordKeys
                PageSection("From 1Password", accessory: { if !rows.isEmpty { PageSectionCount(text: "\(rows.count)") } }) {
                    if rows.isEmpty {
                        PageEmptyLine("No keys come from it yet.", hint: "Use op://vault/item/field in a connector's key.")
                    } else {
                        PageGrid {
                            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                                PageRow(title: row.connector.name, subtitle: KeysStore.keyLabel(row.key.name, connector: row.connector.name), trailing: .chevron,
                                        open: { opened = .connector(row.connector.id) }) {
                                    KeyConnectorLogo(connector: row.connector)
                                }
                            }
                        }
                    }
                }
            } else {
                PageFooter("Use a service account with read access only to a dedicated shared vault. The 1Password CLI must be installed on the computer.")
            }
            if let error { PageErrorLine(error) }
        } else if let error {
            PageErrorState(error) { Task { await read() } }
        } else {
            PageSection("From 1Password") { PageSkeleton(rows: 3) }
        }
    }

    /// The Keys page reads this once; a page opened before that answered, or after it failed, reads it again.
    private func read() async {
        guard keys.onePassword == nil else { return }
        error = nil
        #if DEBUG
        if DemoScreens.active { return }
        #endif
        do {
            keys.onePassword = try await keys.store.ready().credentialStatus().onePasswordConnected
        } catch {
            self.error = "Couldn't read 1Password. " + error.localizedDescription
        }
    }

    private func save(_ value: String) async {
        guard !busy else { return }
        busy = true
        error = nil
        defer { busy = false }
        #if DEBUG
        if DemoScreens.active {
            keys.onePassword = !value.isEmpty
            return
        }
        #endif
        do {
            keys.onePassword = try await keys.store.ready().setOnePasswordToken(value).onePasswordConnected
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// The service account token, typed once and never shown again.
private struct OnePasswordTokenSheet: View {
    let keys: KeysStore
    @Environment(\.dismissModal) private var dismiss
    @State private var token = ""
    @State private var saving = false
    @State private var error: String?

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("1Password") {
                if saving { Spinner() }
                else { IconButton("Save token", systemImage: "checkmark") { save() }.disabled(token.isEmpty) }
            }
            CardForm {
                CardSection(footer: "Use a service account with read access only to a dedicated shared vault.") {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Service account token").font(.caption).foregroundStyle(Palette.secondary)
                        SecureField("Paste your token", text: $token).plainTextInput().accessibilityLabel("Service account token")
                    }
                }
                if let error { Text(error).foregroundStyle(Palette.danger) }
            }
        }
        .background(Palette.background)
        .textFieldStyle(.plain)
        .onDisappear { token = "" }
    }

    private func save() {
        guard !saving else { return }
        saving = true
        error = nil
        Task {
            defer { saving = false }
            #if DEBUG
            if DemoScreens.active {
                keys.onePassword = true
                dismiss()
                return
            }
            #endif
            do {
                keys.onePassword = try await keys.store.ready().setOnePasswordToken(token).onePasswordConnected
                token = ""
                dismiss()
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}
