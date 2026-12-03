import KithKit
import SwiftUI

/// A connected Composio app (B4's layout): its account, who has it, Reconnect and Disconnect. A signed-out app leads
/// with the banner and its Sign in. Opened from the Apps rows, the catalogue search and the Installed list.
struct ComposioManageSheet: View {
    private enum Mode { case page, signIn }

    let changed: () -> Void
    /// The app as the host has it now: Reconnect and Sign in change it under this page.
    @State private var app: ComposioApp
    @State private var grants: ConnectorGrantStore
    @State private var mode = Mode.page
    @State private var giving = false
    @State private var confirming = false
    @State private var disconnecting = false
    @State private var error: String?
    /// Set once the app is gone though some grants were left (the host's "Disconnected, but…" sentence).
    @State private var gone: String?
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss

    init(app: ComposioApp, changed: @escaping () -> Void) {
        self.changed = changed
        _app = State(initialValue: app)
        _grants = State(initialValue: ConnectorGrantStore(ids: [app.connectorId]))
    }

    private var signedOut: Bool { app.state == .signedOut }
    private var holders: [String] { grants.available.holders(of: app.connectorId) }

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
        .kithDialog("Disconnect \(app.name)?", isPresented: $confirming,
                    message: ComposioWords.disconnectMessage(app: app.name, agents: holders.map(name))) {
            [DialogAction("Disconnect", destructive: true) { Task { await disconnect() } }]
        }
    }

    // MARK: pages

    private var page: some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton { dismiss() }.keyboardShortcut(.cancelAction)
            } title: {
                Text("").font(.body.weight(.semibold))
            } trailing: {
                EmptyView()
            }
            PageScroll {
                IdentityHeader(name: app.name) {
                    AppLogo(url: app.logo, name: app.name, size: 64)
                } context: {
                    PageContextLine("Through Composio")
                }
                if signedOut { banner } else { account }
                whoHasIt
                PageGrid {
                    if !signedOut {
                        ManageActionRow(title: "Reconnect", systemImage: "arrow.clockwise", disabled: model.isOffline || disconnecting) { mode = .signIn }
                    }
                    ManageActionRow(title: "Disconnect \(app.name)", systemImage: nil, destructive: true,
                                    disabled: disconnecting || model.isOffline) { confirming = true }
                }
                if let error { PageErrorLine(error) }
            }
        }
    }

    /// The problem first, with the one button that fixes it.
    private var banner: some View {
        HStack(spacing: 12) {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.warning)
            VStack(alignment: .leading, spacing: 2) {
                Text("Signed out").font(.body.weight(.medium)).foregroundStyle(Palette.text)
                Text("Agents can't use \(app.name) until you sign in again.").font(.subheadline).foregroundStyle(Palette.secondary)
            }
            Spacer(minLength: 8)
            FixPill(label: "Sign in", busy: model.isOffline) { mode = .signIn }
        }
        .padding(14)
        .background(Palette.warning.opacity(0.12), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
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
                        if busy(agent) { Spinner() } else { FixPill(label: "Remove") { Task { await grants.remove(agent: agent, model) } } }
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
        VStack(spacing: 0) {
            ModalHeader(app.name) { IconButton("Done", systemImage: "checkmark") { dismiss() } }
            CardForm { CardSection { Text(text).foregroundStyle(Palette.danger) } }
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
            // The host's sentence says whether anything changed; "Disconnected, but…" means the app is gone.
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

/// A row that does something: Reconnect, Disconnect. Destructive ones read in the danger colour.
private struct ManageActionRow: View {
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
