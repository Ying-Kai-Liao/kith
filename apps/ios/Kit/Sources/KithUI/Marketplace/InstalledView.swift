import AuthenticationServices
import KithKit
import SwiftUI

/// Extensions › Installed: the connectors, or the skills, on this computer, with who uses each. An `InnerPage` pushed
/// from Extensions (Back "Extensions"). The host sends no version or start-failure data yet, so the board's Updates
/// section and "Won't start" state are not drawn.
struct InstalledView: View {
    enum Focus { case connectors, skills, all }

    let focus: Focus
    @Environment(BotStore.self) private var model
    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(\.openURL) private var openURL
    @State private var detailing: ConnectorRef?
    @State private var giving: ConnectorRef?
    @State private var signingIn: String?
    /// The sheets a Composio row opens (manage, sign in, give); the apps themselves come from the installed list.
    @State private var composio = ComposioCatalog()
    /// The Composio app whose page is pushed over this list.
    @State private var managing: ComposioApp?
    @State private var viewingSkill: SkillRef?
    /// `kith connectors --json`: which agents hold each connector. Nil until read; a failed read leaves the rows without it.
    @State private var available: [KithAvailableConnector]?

    var body: some View {
        InnerPage(focus == .all ? "Installed" : focus == .connectors ? "Connectors" : "Skills", back: "Extensions") {
            TileIcon(systemName: "puzzlepiece.extension", size: 36)
        } context: {
            PageContextLine(model.hostName)
        } content: {
            list
        }
        .navigationDestination(item: $managing) { app in
            ComposioManageSheet(app: app, back: "Installed") { Task { await model.refreshPlugins(); await loadHolders() } }
        }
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

    /// The row's second line: "Signed out" first when there is a problem, then the agents that have it; else what the
    /// connector is. Status lines are never dropped (`.truncate`); a description follows the rule: a whole phrase or nothing (`.hide`).
    private func status(_ c: InstalledConnector) -> (text: String, shorter: [String], warning: Bool, fit: SubtitleFit) {
        let who = users(of: c.id)
        if c.needsSignIn {
            guard let who, !who.isEmpty else { return ("Signed out", [], true, .truncate) }
            return ("Signed out · " + who.joined(separator: ", "), ["Signed out"], true, .truncate)
        }
        if let who {
            if who.isEmpty { return ("No agent has it yet", [], false, .truncate) }
            return (who.joined(separator: ", "), [], false, .truncate)
        }
        if c.kind == "composio" { return ("Through Composio", [], false, .truncate) }
        let line = SubtitleRule.variants(c.description.isEmpty ? (c.command ?? c.url ?? "") : c.description)
        return (line.text, line.shorter, false, .hide)
    }

    @ViewBuilder private var list: some View {
        if focus != .skills {
            if model.installedConnectors.isEmpty {
                if focus == .connectors || model.installedSkills.isEmpty { PageEmptyLine("No connectors yet.", hint: "Add one from Extensions.") }
            } else {
                PageSection("Connectors", accessory: { PageSectionCount(text: "\(model.installedConnectors.count)") }) {
                    PageGrid {
                        ForEach(model.installedConnectors) { c in
                            let line = status(c)
                            let app = ComposioApp(installed: c)
                            InstalledRow(title: c.name, subtitle: line.text, shorter: line.shorter, warning: line.warning, whenNothingFits: line.fit, open: {
                                // A Composio app has its own page: no keys, Disconnect instead of Remove.
                                if let app { managing = app } else { detailing = ConnectorRef(id: c.id) }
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
                                } else if let who = available?.holders(of: c.id), who.isEmpty {
                                    FixPill(label: "Give") {
                                        if let app { composio.sheet = .give(app) } else { giving = ConnectorRef(id: c.id) }
                                    }
                                } else {
                                    InstalledChevron()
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
                if focus == .skills { PageEmptyLine("No skills yet.", hint: "Add one from Extensions.") }
            } else {
                PageSection("Skills", accessory: { PageSectionCount(text: "\(model.installedSkills.count)") }) {
                    PageGrid {
                        ForEach(model.installedSkills) { s in
                            InstalledRow(title: s.name, subtitle: SubtitleRule.variants(s.description).text, shorter: SubtitleRule.variants(s.description).shorter, whenNothingFits: .hide, open: { viewingSkill = SkillRef(s) }) {
                                SkillGlyph().frame(width: 46, height: 46)
                            } accessory: {
                                InstalledChevron()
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
            Spacer(minLength: 8)
            accessory
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .help(subtitle)
    }

    private var label: some View {
        HStack(spacing: 12) {
            icon
            VStack(alignment: .leading, spacing: 0) {
                Text(title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                SubtitleLine(text: subtitle, shorter: shorter, whenNothingFits: whenNothingFits, warning: warning)
            }
        }
        .contentShape(Rectangle())
    }
}

/// The row's last slot when nothing needs doing: it opens the item, like a chevron on a page row.
private struct InstalledChevron: View {
    var body: some View {
        Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
            .frame(width: 28, alignment: .trailing)
    }
}
