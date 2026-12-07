import KithKit
import SwiftUI

/// Why a connect attempt stopped; the messages are Composio's own words, shown as they came.
private enum Stopped {
    case failed
    case timeout
    /// Composio can't sign in to the app for the owner (the connect call itself was refused).
    case unsupported(String)
    case error(String)
}

/// Connects one app: Composio's sign-in page (opened here, finished anywhere), or a form for apps that use a key.
/// When it works the sheet becomes "Who can use it?" (`picker`); a sign-in again (`picker` false) goes back to where it
/// came from (`onFinished`, or closes); a connection request card (`requestId`) says which agent can use the app now.
struct ComposioConnectSheet: View {
    let app: ComposioApp
    var requestId: String? = nil
    /// The agent that asked for the app (a request card).
    var agentName: String? = nil
    var picker = true
    /// Reconnect from the manage page: a Back instead of the close button.
    var onBack: (() -> Void)? = nil
    /// A sign-in again returns here when it works.
    var onFinished: (() -> Void)? = nil
    /// Once, when the sheet goes away after the app was connected.
    let done: () -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var plan: ComposioConnect?
    @State private var values: [String: String] = [:]
    /// The account is active (whatever happened after).
    @State private var connected = false
    /// Set when the app is connected from Extensions (a request card has its own approval), to pick who can use it.
    @State private var grants: ConnectorGrantStore?
    @State private var saving = false
    @State private var stopped: Stopped?
    /// Each Try again starts the connect over.
    @State private var attempt = 0
    /// The account is active but the request card couldn't be finished: said inline, retried without connecting again.
    @State private var note: String?
    @State private var retrying = false

    var body: some View {
        Group {
            if let grants {
                ComposioConnectedPicker(app: app, store: grants)
            } else {
                VStack(spacing: 0) {
                    header
                    form
                }
                .background(Palette.background)
            }
        }
        .task(id: attempt) { await start() }
        .onDisappear { values.removeAll(); if connected { done() } }
    }

    // MARK: header and form

    @ViewBuilder private var header: some View {
        if let onBack {
            ScreenHeader {
                BackButton(action: onBack)
            } title: {
                Text("Connect \(app.name)").font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            } trailing: {
                headerAction
            }
        } else {
            ModalHeader("Connect \(app.name)") { headerAction }
        }
    }

    @ViewBuilder private var headerAction: some View {
        if connected {
            IconButton("Done", systemImage: "checkmark") { dismiss() }
        } else if plan?.status == "needsFields", stopped == nil {
            if saving {
                Spinner()
            } else {
                IconButton("Connect", systemImage: "checkmark") { submit() }
                    .disabled(plan?.fields?.contains { $0.required && (values[$0.name] ?? "").isEmpty } ?? true)
            }
        }
    }

    private var form: some View {
        CardForm {
            CardSection {
                HStack(spacing: 14) {
                    AppLogo(url: app.logo, name: app.name, size: 52)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.name).font(.title3.weight(.semibold))
                        // The first sentence, whole: it wraps rather than being cut off.
                        let about = ComposioWords.firstSentence(app.description)
                        if !about.isEmpty {
                            Text(about).font(.subheadline).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                .padding(.vertical, 4)
            }
            state
        }
        .textFieldStyle(.plain)
    }

    @ViewBuilder private var state: some View {
        if connected {
            CardSection {
                Label {
                    Text(agentName != nil && note == nil ? "Connected. \(agentName ?? "") can use it now." : "Connected").foregroundStyle(Palette.ink)
                } icon: { DoneMark() }
                if let note {
                    Text(note).foregroundStyle(Palette.danger)
                    Button(retrying ? "Trying…" : "Try again") { retryFinish() }
                        .buttonStyle(.secondary)
                        .disabled(retrying)
                }
            }
        } else if case .unsupported(let message) = stopped {
            CardSection {
                Text("Composio can't sign in to \(app.name) for you yet. \(message)").foregroundStyle(Palette.danger)
                if let url = URL(string: composioSetupSite) {
                    WebLink("Set it up at platform.composio.dev", url: url).font(.footnote)
                }
            }
        } else if let stopped {
            CardSection {
                Text(stoppedText(stopped)).foregroundStyle(Palette.danger).textSelection(.enabled)
                HStack(spacing: 8) {
                    if case .timeout = stopped { reopen }
                    Button("Try again") { values.removeAll(); attempt += 1 }.buttonStyle(.secondary)
                }
            }
        } else if let plan, plan.status == "needsFields" {
            CardSection(footer: "Sent to Composio, which keeps it for \(app.name).") {
                ForEach(plan.fields ?? [], id: \.name) { f in
                    VStack(alignment: .leading, spacing: 4) {
                        // A label of its own: the placeholder alone is too faint to read as the field's name.
                        Text(f.label + (f.required ? "" : " (optional)")).font(.caption.weight(.medium)).foregroundStyle(Palette.secondary)
                        Group {
                            if f.secret {
                                SecureField(f.label, text: binding(f.name))
                            } else {
                                TextField(f.label, text: binding(f.name))
                            }
                        }
                        .plainTextInput()
                        if let d = f.description {
                            Text(d + (f.required ? "" : " (optional)")).font(.caption).foregroundStyle(Palette.secondary)
                        }
                    }
                }
            }
        } else if let plan, plan.status == "redirect" {
            CardSection(footer: "This updates by itself when you're done.") {
                Text("Sign in to \(app.name) in your browser.").foregroundStyle(Palette.text)
                reopen
                waiting("Waiting for \(app.name)…")
            }
        } else {
            CardSection { waiting("Getting the sign-in page…") }
        }
    }

    private func waiting(_ text: String) -> some View {
        HStack(spacing: 8) {
            Spinner()
            Text(text).foregroundStyle(Palette.secondary)
        }
    }

    @ViewBuilder private var reopen: some View {
        if let url = plan?.url.flatMap(URL.init(string:)) {
            Button("Open the sign-in page again", systemImage: "safari") { openURL(url) }
                .buttonStyle(.secondary)
        }
    }

    private func stoppedText(_ stopped: Stopped) -> String {
        switch stopped {
        case .failed: "Signing in to \(app.name) didn't finish."
        case .timeout: "Still waiting. Open the sign-in page again, or close this and try later."
        case .unsupported(let message), .error(let message): message
        }
    }

    private func binding(_ name: String) -> Binding<String> {
        Binding(get: { values[name] ?? "" }, set: { values[name] = $0 })
    }

    // MARK: connecting

    private func start() async {
        plan = nil
        stopped = nil
        guard !connected else { return }
        #if DEBUG
        if ConnectorsDemo.on { plan = ConnectorsDemo.connectPlan(app.slug); return }
        #endif
        let client: HostClient
        do { client = try await model.ready() } catch {
            if !Task.isCancelled { stopped = .error(error.localizedDescription) }
            return
        }
        let first: ComposioConnect
        do {
            first = try await client.composioConnect(app.slug)
        } catch {
            if !Task.isCancelled { stopped = .unsupported(error.localizedDescription) }
            return
        }
        guard !Task.isCancelled else { return }
        plan = first
        guard first.status == "redirect", let id = first.connection else { return }
        if let url = first.url.flatMap(URL.init(string:)) { openURL(url) }
        await wait(for: id, client: client)
    }

    /// Polls until the sign-in finishes, for up to 10 minutes. A few failed reads in a row are a flaky link; more than
    /// that is the host's answer, shown as it is.
    private func wait(for id: String, client: HostClient) async {
        var misses = 0
        for _ in 0..<300 {
            try? await Task.sleep(for: .seconds(2))
            if Task.isCancelled { return }
            let state: ComposioConnectionState
            do {
                state = try await client.composioConnection(id)
                misses = 0
            } catch {
                if Task.isCancelled { return }
                misses += 1
                if misses >= 3 { stopped = .error(error.localizedDescription); return }
                continue
            }
            if state.status == "active" { await finish(client); return }
            if ComposioWords.finishedBadly(state.status) { stopped = .failed; return }
        }
        stopped = .timeout
    }

    /// The account is active: tell the request card (a failure there doesn't undo the connection), then move on.
    private func finish(_ client: HostClient) async {
        values.removeAll()
        connected = true
        await model.refreshPlugins()
        if requestId != nil {
            await finishRequest(client)
        } else {
            moveOn()
        }
    }

    private func finishRequest(_ client: HostClient) async {
        guard let requestId else { return }
        do {
            try await client.finishConnectionRequest(requestId, connectorId: app.connectorId)
            note = nil
        } catch {
            note = "The request wasn't marked done: \(error.localizedDescription)"
        }
    }

    /// Try again on the note finishes the request only; the account stays connected.
    private func retryFinish() {
        guard !retrying else { return }
        retrying = true
        Task {
            defer { retrying = false }
            if let client = try? await model.ready() { await finishRequest(client) }
        }
    }

    private func moveOn() {
        if picker {
            grants = ConnectorGrantStore(ids: [app.connectorId])
        } else if let onFinished {
            onFinished()
        } else {
            dismiss()
        }
    }

    private func submit() {
        guard let mode = plan?.mode, !saving else { return }
        saving = true
        Task {
            defer { saving = false }
            do {
                let client = try await model.ready()
                let state = try await client.composioConnect(app.slug, mode: mode, fields: values.filter { !$0.value.isEmpty })
                if state.status == "active" { await finish(client) } else { stopped = .failed }
            } catch {
                stopped = .error(error.localizedDescription)
            }
        }
    }
}

private let composioSetupSite = "https://platform.composio.dev"

/// "<App> is connected / Pick the agents that should have it." after a fresh connect.
struct ComposioConnectedPicker: View {
    let app: ComposioApp
    let store: ConnectorGrantStore
    @Environment(\.dismissModal) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(app.name) {
                IconButton("Done", systemImage: "checkmark") { dismiss() }
            }
            WhoCanUseIt(title: app.name, store: store, verb: "connected")
        }
        .background(Palette.background)
    }
}
