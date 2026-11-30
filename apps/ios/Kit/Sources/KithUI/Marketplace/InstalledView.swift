import AuthenticationServices
import KithKit
import SwiftUI

struct InstalledView: View {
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
                Text("Connectors & skills").font(.body.weight(.semibold)).foregroundStyle(Palette.text)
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
        CardForm {
            if model.installedConnectors.isEmpty && model.installedSkills.isEmpty {
                EmptyState(icon: "shippingbox", title: "Nothing installed", detail: "Connectors and skills you add show up here.")
            }
            if !model.installedConnectors.isEmpty {
                // TODO(F4): an Update row once the host sends `available` on a connector.
                CardSection("Connectors") {
                    ForEach(model.installedConnectors) { c in
                        InstalledRow(title: c.name, subtitle: subtitle(c)) {
                            if c.kind == "composio" {
                                AppLogo(url: c.logo, name: c.name, size: 32)
                            } else {
                                ServiceLogo(website: nil, name: c.name, registryName: c.registryName, size: 32)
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
            if !model.installedSkills.isEmpty {
                CardSection("Skills") {
                    ForEach(model.installedSkills) { s in
                        InstalledRow(title: s.name, subtitle: s.description, open: { viewingSkill = SkillRef(s) }) {
                            SkillGlyph().frame(width: 32, height: 32)
                        } accessory: {
                            EmptyView()
                        } remove: {
                            removing = Removal(id: s.id, name: s.name, isSkill: true)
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

/// A quiet "nothing here" message (replaces `ContentUnavailableView`).
private struct EmptyState: View {
    let icon: String
    let title: String
    let detail: String

    var body: some View {
        VStack(spacing: 8) {
            Image(systemName: icon).font(.system(size: 28)).foregroundStyle(Palette.tertiary).accessibilityHidden(true)
            Text(title).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            Text(detail).font(.subheadline).foregroundStyle(Palette.secondary).multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 40)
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
