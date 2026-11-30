import AuthenticationServices
import KithKit
import SwiftUI

struct InstallConnectorSheet: View {
    let item: MarketConnector
    var requestId: String? = nil
    let done: () -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(\.openURL) private var openURL
    @State private var optionId = ""
    @State private var values: [String: String] = [:]
    @State private var installed: InstalledConnector?
    @State private var started = false
    @State private var saving = false
    @State private var error: String?
    /// Set once the connector is installed and verified (a setup card goes straight back to its card instead).
    @State private var grants: ConnectorGrantStore?

    private var option: MarketConnector.InstallOption? {
        item.options.first { $0.id == optionId } ?? item.options.first
    }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(grants == nil ? "Add connector" : item.title) {
                if grants != nil {
                    IconButton("Done", systemImage: "checkmark") { finish() }
                } else if saving {
                    Spinner()
                } else {
                    IconButton("Add", systemImage: "plus") { install() }
                        .disabled(installed == nil && (option?.inputs.contains { $0.required && (values[$0.name] ?? $0.default ?? "").isEmpty } ?? true))
                }
            }
            if let grants {
                WhoCanUseIt(title: item.title, store: grants)
            } else {
                form
            }
        }
        .background(Palette.background)
        .task {
            guard !started else { return }
            started = true
            if item.options.count == 1 && item.options[0].inputs.isEmpty { install() }
        }
        .onDisappear { values.removeAll() }
    }

    private var form: some View {
        CardForm {
            CardSection {
                VStack(alignment: .leading, spacing: 6) {
                    Text(item.title).font(.title3.weight(.semibold))
                    if let d = item.description { Text(d).foregroundStyle(Palette.secondary) }
                    if let w = item.website, let url = URL(string: w) {
                        WebLink(w, url: url).font(.footnote).lineLimit(1)
                    }
                }
                .padding(.vertical, 4)
            }
            if item.options.count > 1 {
                CardSection("Runs") {
                    ChoiceList(selection: $optionId, options: item.options.map { o in
                        (id: o.id, label: o.kind == "remote" ? "Hosted by \(item.title)" : "On \(model.hostName) (\(o.kind))", detail: nil)
                    })
                }
            }
            if let option {
                CardSection("Setup", footer: "Keys are saved on \(model.hostName) only.") {
                    if option.inputs.isEmpty {
                        Text(option.kind == "remote"
                            ? "No keys needed here. If \(item.title) wants you to sign in, its sign-in page opens next."
                            : "No setup needed.")
                            .foregroundStyle(Palette.secondary)
                    }
                    ForEach(option.inputs) { input in
                        VStack(alignment: .leading, spacing: 4) {
                            Group {
                                if input.secret {
                                    SecureField(input.name, text: binding(input))
                                } else {
                                    TextField(input.name, text: binding(input), prompt: Text(input.default ?? input.placeholder ?? input.name))
                                }
                            }
                            .plainTextInput()
                            if let d = input.description {
                                Text(d + (input.required ? "" : " (optional)")).font(.caption).foregroundStyle(Palette.secondary)
                            }
                        }
                    }
                }
            }
            if let error {
                CardSection {
                    Text(error).foregroundStyle(Palette.danger)
                    if !saving { Button("Retry") { install() }.buttonStyle(.secondary) }
                }
            }
        }
        .textFieldStyle(.plain)
        .onAppear { optionId = item.options.first?.id ?? "" }
    }

    private func binding(_ input: MarketConnector.Input) -> Binding<String> {
        Binding(get: { values[input.name] ?? "" }, set: { values[input.name] = $0 })
    }

    private func finish() {
        done()
        dismiss()
    }

    private func install() {
        guard let option else { return }
        saving = true
        error = nil
        Task {
            do {
                guard let client = model.client else { return }
                let c: InstalledConnector
                if let installed { c = try await client.connectors().first(where: { $0.id == installed.id }) ?? installed }
                else {
                    c = try await model.installConnector(item, option: option.id, inputs: values)
                    installed = c
                    values.removeAll()
                }
                if c.needsSignIn {
                    let signedIn = try await ConnectorSignInFlow(model: model, webAuthenticationSession: webAuthenticationSession, openURL: openURL).signIn(c.id)
                    // Cancelled: it stays installed and signed out, which the Installed list shows.
                    if !signedIn {
                        await model.refreshPlugins()
                        saving = false
                        return
                    }
                }
                if let requestId {
                    try await client.finishConnectionRequest(requestId, connectorId: c.id)
                } else {
                    try await client.verifyConnector(c.id)
                }
                await model.refreshPlugins()
                if requestId == nil {
                    grants = ConnectorGrantStore(ids: [c.id])
                } else {
                    finish()
                }
            } catch {
                self.error = error.localizedDescription
            }
            saving = false
        }
    }
}
