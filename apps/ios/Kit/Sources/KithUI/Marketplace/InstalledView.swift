import AuthenticationServices
import KithKit
import SwiftUI

/// Extensions › Installed: the connectors, or the skills, on this computer, with who uses each and Remove.
struct InstalledView: View {
    enum Focus { case connectors, skills }

    let focus: Focus
    let back: () -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(\.openURL) private var openURL
    @State private var removing: Removal?
    @State private var signingIn: String?
    @State private var viewingSkill: SkillRef?
    /// `kith connectors --json`: which agents hold each connector. Nil until read; a failed read leaves the rows without it.
    @State private var available: [KithAvailableConnector]?

    private struct Removal: Identifiable {
        let id: String
        let name: String
        let isSkill: Bool
        /// The agents that lose it (the host takes their grants with it).
        var users: [String]?
    }

    var body: some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton(action: back).keyboardShortcut(.cancelAction)
            } title: {
                Text(focus == .connectors ? "Connectors" : "Skills").font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            } trailing: {
                EmptyView()
            }
            list
        }
        .background(Palette.background)
        .kithSheet(item: $viewingSkill) { SkillSheet(skill: $0) }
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

    private func subtitle(_ c: InstalledConnector) -> String {
        var parts: [String] = []
        if c.auth == "signedOut" { parts.append("Signed out") } else if c.auth == "signedIn" { parts.append("Signed in") }
        if let who = users(of: c.id) {
            parts.append(who.isEmpty ? "No agent uses it yet" : "Used by " + who.formatted(.list(type: .and)))
        }
        return parts.isEmpty ? (c.command ?? c.url ?? c.description) : parts.joined(separator: " · ")
    }

    private var list: some View {
        PageScroll {
            if focus == .connectors {
                if model.installedConnectors.isEmpty {
                    PageEmptyLine("No connectors yet. Add one from Extensions.")
                } else {
                    // TODO(F4): an Update row once the host sends `available` on a connector.
                    PageSection("Connectors", accessory: { PageSectionCount(text: "\(model.installedConnectors.count)") }) {
                        PageGrid {
                            ForEach(model.installedConnectors) { c in
                                InstalledRow(title: c.name, subtitle: subtitle(c)) {
                                    if c.kind == "composio" {
                                        AppLogo(url: c.logo, name: c.name, size: 46)
                                    } else {
                                        ServiceLogo(website: nil, name: c.name, registryName: c.registryName, size: 46)
                                    }
                                } accessory: {
                                    if signingIn == c.id {
                                        Spinner()
                                    } else if c.needsSignIn {
                                        Button("Sign in") { signIn(c.id) }
                                            .buttonStyle(PrimaryButtonStyle())
                                            .controlSize(.small)
                                    }
                                } remove: {
                                    removing = Removal(id: c.id, name: c.name, isSkill: false, users: users(of: c.id))
                                }
                            }
                        }
                    }
                }
            } else if model.installedSkills.isEmpty {
                PageEmptyLine("No skills yet. Add one from Extensions.")
            } else {
                PageSection("Skills", accessory: { PageSectionCount(text: "\(model.installedSkills.count)") }) {
                    PageGrid {
                        ForEach(model.installedSkills) { s in
                            InstalledRow(title: s.name, subtitle: s.description, open: { viewingSkill = SkillRef(s) }) {
                                SkillGlyph().frame(width: 46, height: 46)
                            } accessory: {
                                EmptyView()
                            } remove: {
                                removing = Removal(id: s.id, name: s.name, isSkill: true)
                            }
                        }
                    }
                }
            }
        }
        .kithDialog(
            "Remove \(removing?.name ?? "")?",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            message: removing.map { removalMessage($0) }
        ) {
            guard let r = removing else { return [] }
            return [DialogAction("Remove", destructive: true) {
                Task {
                    do {
                        if r.isSkill { try await model.removeSkill(r.id) } else { try await model.removeConnector(r.id) }
                    } catch {
                        model.lastError = error.localizedDescription
                    }
                    await loadHolders()
                }
            }]
        }
    }

    private func removalMessage(_ r: Removal) -> String {
        if r.isSkill { return "Bots stop using this skill." }
        let who = switch r.users {
        case nil: "Agents that have it lose it."
        case let names? where names.isEmpty: "No agent uses it now."
        case let names?: names.formatted(.list(type: .and)) + " lose it."
        }
        return who + " The keys saved for it are deleted."
    }

    private func signIn(_ id: String) {
        signingIn = id
        Task {
            do {
                try await ConnectorSignInFlow(model: model, webAuthenticationSession: webAuthenticationSession, openURL: openURL).signIn(id)
            } catch {
                model.lastError = error.localizedDescription
            }
            signingIn = nil
        }
    }
}

private struct InstalledRow<Icon: View, Accessory: View>: View {
    let title: String
    let subtitle: String
    /// Opens the item's details from its name.
    var open: (() -> Void)?
    @ViewBuilder let icon: Icon
    @ViewBuilder let accessory: Accessory
    let remove: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            if let open {
                Button(action: open) { label }.buttonStyle(.plain)
            } else {
                label
            }
            Spacer(minLength: 12)
            accessory
            Button("Remove \(title)", systemImage: "trash", role: .destructive, action: remove)
                .labelStyle(.iconOnly)
                .buttonStyle(.plain)
                .foregroundStyle(Palette.secondary)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
                .help("Remove")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .help(subtitle)
    }

    private var label: some View {
        HStack(spacing: 12) {
            icon
            VStack(alignment: .leading, spacing: 2) {
                Text(title).foregroundStyle(Palette.text).lineLimit(1)
                Text(subtitle).font(.caption).foregroundStyle(Palette.secondary).lineLimit(1)
            }
        }
        .contentShape(Rectangle())
    }
}
