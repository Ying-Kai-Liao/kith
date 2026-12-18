import KithKit
import SwiftUI

/// A connected Composio app (B4's layout): its account, who has it, Reconnect and Disconnect. A signed-out app leads
/// with the alert and its Sign in. An `InnerPage`: pushed from the Installed list (`back` names it), or a sheet's
/// root (no `back`: Close) when opened from the Apps rows and the catalogue search.
struct ComposioManageSheet: View {
    private enum Mode { case page, signIn }

    let changed: () -> Void
    /// The page this was pushed from; nil when it is a sheet's first page.
    let back: String?
    /// The app as the host has it now: Reconnect and Sign in change it under this page.
    @State private var app: ComposioApp
    @State private var grants: ConnectorGrantStore
    @State private var mode = Mode.page
    @State private var giving = false
    @State private var disconnecting = false
    @State private var error: String?
    /// Set once the app is gone though some grants were left (the host's "Couldn't finish removing…" sentence).
    @State private var gone: String?
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismissModal
    @Environment(\.dismiss) private var dismissPush

    init(app: ComposioApp, back: String? = nil, changed: @escaping () -> Void) {
        self.changed = changed
        self.back = back
        _app = State(initialValue: app)
        _grants = State(initialValue: ConnectorGrantStore(ids: [app.connectorId]))
    }

    private var signedOut: Bool { app.state == .signedOut }
    private var holders: [String] { grants.available.holders(of: app.connectorId) }

    /// Pops the page when it was pushed; slides the sheet away when it is the sheet's root.
    private func dismiss() { if back == nil { dismissModal() } else { dismissPush() } }

    private func name(_ agent: String) -> String { model.bots.values.first { $0.hqAgent == agent }?.name ?? agent }

    var body: some View {
        Group {
            if let gone {
                goneNote(gone)
            } else if mode == .signIn {
                ComposioConnectSheet(app: app, picker: false, onBack: { mode = .page }, onFinished: { mode = .page; Task { await reload() } }, done: changed)
            } else {
                page
            }
        }
        .background(Palette.background)
        .task { await grants.refresh(model) }
        .kithSheet(isPresented: $giving) { GiveConnectorSheet(connector: app.connectorId, name: app.name, verb: "connected") }
        .onChange(of: giving) { _, now in if !now { Task { await grants.refresh(model); changed() } } }
    }

    // MARK: pages

    private var page: some View {
        let built = InnerPage(app.name, root: back == nil, back: back, thing: true) {
            AppLogo(url: app.logo, name: app.name, size: 64)
        } context: {
            if let line = app.description, !line.isEmpty { PageContextLine(line) }
        } content: {
            if !signedOut { account }
            whoHasIt
            if !signedOut {
                PageGrid {
                    ManageActionRow(title: "Reconnect", systemImage: "arrow.clockwise", chevron: false, disabled: model.isOffline || disconnecting) { mode = .signIn }
                }
            }
            if let error { PageErrorLine(error) }
            PageEndButton("Disconnect \(app.name)", role: .destructive,
                          confirm: (title: "Disconnect \(app.name)?",
                                    message: ComposioWords.disconnectMessage(app: app.name, agents: holders.map(name)),
                                    action: "Disconnect")) { Task { await disconnect() } }
                .disabled(disconnecting || model.isOffline)
                .opacity(disconnecting || model.isOffline ? 0.4 : 1)
        }
        return signedOut
            ? AnyView(built.alert {
                PageAlert(title: "Signed out", detail: "Agents can’t use \(app.name) until you sign in again.",
                          action: model.isOffline ? nil : .init("Sign in") { mode = .signIn })
            })
            : AnyView(built)
    }

    private var account: some View {
        PageSection("Account") {
            PageGrid {
                PageRow(title: "Connected account", subtitle: app.account ?? "Connected") {
                    TileIcon(systemName: "person.crop.circle")
                }
            }
        }
    }

    private var whoHasIt: some View {
        PageSection("Who has it") {
            if holders.isEmpty { PageEmptyLine("No agent has it yet.") }
            PageGrid {
                ForEach(holders, id: \.self) { agent in
                    // Not a PageRow: with no subtitle its empty second line pushes the name above the avatar and Remove.
                    HStack(spacing: 14) {
                        ComposioAgentFace(agent: agent).frame(width: 46, height: 46)
                        Text(name(agent)).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                        Spacer(minLength: 8)
                        FixPill(label: "Remove", busy: busy(agent)) { Task { await grants.remove(agent: agent, model) } }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                ManageActionRow(title: "Give to an agent", systemImage: "plus", disabled: model.isOffline) { giving = true }
            }
            if let error = grants.error { PageErrorLine(error) }
        }
    }

    private func busy(_ agent: String) -> Bool {
        model.bots.values.first { $0.hqAgent == agent }.map { grants.busy.contains($0.id) } ?? false
    }

    private func goneNote(_ text: String) -> some View {
        InnerPage(app.name, root: back == nil, back: back, thing: true) {
            AppLogo(url: app.logo, name: app.name, size: 64)
        } context: {
            if let line = app.description, !line.isEmpty { PageContextLine(line) }
        } content: {
            PageErrorLine(text, retry: { Task { await disconnect() } })
        }
    }

    // MARK: actions

    /// Reads the app again from the installed list; a missing row means it was disconnected elsewhere.
    private func reload() async {
        #if DEBUG
        if ConnectorsDemo.on { changed(); return }
        #endif
        do {
            let rows = try await model.ready().connectors()
            if let row = rows.first(where: { $0.id == app.connectorId }) {
                app = ComposioApp(installed: row) ?? app
            } else {
                changed()
                dismiss()
                return
            }
        } catch {
            // The page keeps what it had; the lists read again the next time they load.
        }
        await grants.refresh(model)
        changed()
    }

    private func disconnect() async {
        guard !disconnecting else { return }
        disconnecting = true
        error = nil
        defer { disconnecting = false }
        #if DEBUG
        if ConnectorsDemo.on { return }
        #endif
        do {
            try await model.ready().composioDisconnect(app.slug)
            changed()
            dismiss()
        } catch {
            // The host's sentence says whether anything changed; "Couldn't finish removing…" means part of it is gone.
            let message = error.localizedDescription
            if ComposioWords.disconnectedButLeft(message) {
                changed()
                gone = message
            } else {
                self.error = message
            }
        }
    }
}

/// A row that does something: Reconnect, Give to an agent.
private struct ManageActionRow: View {
    let title: String
    let systemImage: String
    var chevron = true
    var disabled = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            SettingRow(title, icon: systemImage) {
                if chevron { Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary) }
            }
        }
        .buttonStyle(PageRowPressStyle())
        .disabled(disabled)
        .opacity(disabled ? 0.4 : 1)
    }
}
