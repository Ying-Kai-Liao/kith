import AuthenticationServices
import KithKit
import SwiftUI

/// Extensions › Installed: the connectors, or the skills, on this computer, with who uses each and Remove.
struct InstalledView: View {
    enum Focus { case connectors, skills, all }

    let focus: Focus
    let back: () -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(\.openURL) private var openURL
    @State private var detailing: ConnectorRef?
    @State private var giving: ConnectorRef?
    @State private var signingIn: String?
    /// The sheets a Composio row opens (manage, sign in, give); the apps themselves come from the installed list.
    @State private var composio = ComposioCatalog()
    @State private var viewingSkill: SkillRef?
    /// `kith connectors --json`: which agents hold each connector. Nil until read; a failed read leaves the rows without it.
    @State private var available: [KithAvailableConnector]?

    var body: some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton(action: back).keyboardShortcut(.cancelAction)
            } title: {
                Text(focus == .all ? "Installed" : focus == .connectors ? "Connectors" : "Skills").font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            } trailing: {
                EmptyView()
            }
            list
        }
        .background(Palette.background)
        .kithSheet(item: $viewingSkill) { SkillSheet(skill: $0) }
        // Update, change who has it, or remove: the connector's own page.
        .kithSheet(item: $detailing) { ref in
            KeysAndAccountsView(keys: KeysStore(store: model), hostName: model.hostName, route: .connector(ref.id), standalone: true)
        }
        .kithSheet(item: $giving) { ref in
            GiveConnectorSheet(connector: ref.id, name: model.installedConnectors.first { $0.id == ref.id }?.name ?? ref.id)
        }
        .composioSheets(composio) { Task { await model.refreshPlugins(); await loadHolders() } }
        .onChange(of: detailing == nil) { Task { await loadHolders() } }
        .onChange(of: giving == nil) { Task { await loadHolders() } }
        .task { await loadHolders() }
    }

    private func loadHolders() async {
        #if DEBUG
        if DemoScreens.active {
            if ConnectorsDemo.on { ConnectorsDemo.seed(model); available = ConnectorsDemo.available }
            return
        }
        #endif
        if let rows = try? await model.ready().kithConnectorsAvailable() { available = rows }
    }

    /// The names the owner knows the agents by; a kith name with no bot here shows as it is.
    private func users(of id: String) -> [String]? {
        available?.holders(of: id).map { agent in model.bots.values.first { $0.hqAgent == agent }?.name ?? agent }
    }

    /// The row's second line: the problem when there is one, else what the connector is.
    /// Status lines are never dropped (`.truncate`); a description follows the rule: a whole phrase or nothing (`.hide`).
    private func status(_ c: InstalledConnector) -> (text: String, shorter: [String], warning: Bool, fit: SubtitleFit) {
        if c.needsSignIn { return ("Signed out", [], true, .truncate) }
        if c.kind == "composio" { return ("Through Composio", [], false, .truncate) }
        if let who = users(of: c.id), who.isEmpty { return ("No agent has it yet", [], false, .truncate) }
        let line = SubtitleRule.variants(c.description.isEmpty ? (c.command ?? c.url ?? "") : c.description)
        return (line.text, line.shorter, false, .hide)
    }

    private var list: some View {
        PageScroll {
            if focus != .skills {
                if model.installedConnectors.isEmpty {
                    if focus == .connectors || model.installedSkills.isEmpty { PageEmptyLine("No connectors yet. Add one from Extensions.") }
                } else {
                    // TODO(F4): an Update row once the host sends `available` on a connector.
                    PageSection("Connectors", accessory: { PageSectionCount(text: "\(model.installedConnectors.count)") }) {
                        PageGrid {
                            ForEach(model.installedConnectors) { c in
                                let line = status(c)
                                let app = ComposioApp(installed: c)
                                InstalledRow(title: c.name, subtitle: line.text, shorter: line.shorter, warning: line.warning, whenNothingFits: line.fit, open: {
                                    // A Composio app has its own page: no keys, Disconnect instead of Remove.
                                    if let app { composio.sheet = .manage(app) } else { detailing = ConnectorRef(id: c.id) }
                                }) {
                                    if c.kind == "composio" {
                                        AppLogo(url: c.logo, name: c.name, size: 46)
                                    } else {
                                        ServiceLogo(website: nil, name: c.name, registryName: c.registryName, size: 46)
                                    }
                                } accessory: {
                                    if c.needsSignIn {
                                        FixPill(label: "Sign in", busy: signingIn == c.id) {
                                            if let app { composio.sheet = .connect(app, pick: false) } else { signIn(c.id) }
                                        }
                                    } else if let who = available?.holders(of: c.id) {
                                        if who.isEmpty {
                                            FixPill(label: "Give") {
                                                if let app { composio.sheet = .give(app) } else { giving = ConnectorRef(id: c.id) }
                                            }
                                        } else {
                                            FaceStack(agents: who)
                                        }
                                    }
                                }
                            }
                        }
                    }
                    PageFooter("Tap a connector to update it, change who has it or remove it.")
                }
            }
            if focus != .connectors {
                if model.installedSkills.isEmpty {
                    if focus == .skills { PageEmptyLine("No skills yet. Add one from Extensions.") }
                } else {
                    PageSection("Skills", accessory: { PageSectionCount(text: "\(model.installedSkills.count)") }) {
                        PageGrid {
                            ForEach(model.installedSkills) { s in
                                InstalledRow(title: s.name, subtitle: SubtitleRule.variants(s.description).text, shorter: SubtitleRule.variants(s.description).shorter, whenNothingFits: .hide, open: { viewingSkill = SkillRef(s) }) {
                                    SkillGlyph().frame(width: 46, height: 46)
                                } accessory: {
                                    EmptyView()
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    private func signIn(_ id: String) {
        guard signingIn == nil else { return }
        signingIn = id
        Task {
            do {
                try await ConnectorSignInFlow(model: model, webAuthenticationSession: webAuthenticationSession, openURL: openURL).signIn(id)
            } catch {
                model.lastError = error.localizedDescription
            }
            signingIn = nil
            await loadHolders()
        }
    }
}

/// A connector named by id, so a sheet can open for it.
private struct ConnectorRef: Identifiable { let id: String }

private struct InstalledRow<Icon: View, Accessory: View>: View {
    let title: String
    let subtitle: String
    var shorter: [String] = []
    var warning = false
    var whenNothingFits: SubtitleFit = .truncate
    /// Opens the item's details from its name.
    var open: (() -> Void)?
    @ViewBuilder let icon: Icon
    @ViewBuilder let accessory: Accessory

    var body: some View {
        HStack(spacing: 12) {
            if let open {
                Button(action: open) { label }.buttonStyle(.plain)
            } else {
                label
            }
            Spacer(minLength: 12)
            accessory
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .help(subtitle)
    }

    private var label: some View {
        HStack(spacing: 12) {
            icon
            VStack(alignment: .leading, spacing: 0) {
                Text(title).foregroundStyle(Palette.text).lineLimit(1)
                SubtitleLine(text: subtitle, shorter: shorter, whenNothingFits: whenNothingFits, font: .caption, warning: warning)
            }
        }
        .contentShape(Rectangle())
    }
}
