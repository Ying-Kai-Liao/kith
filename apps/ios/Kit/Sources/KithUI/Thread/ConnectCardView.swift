import AuthenticationServices
import KithKit
import SwiftUI

// The Connect card (DESIGN.md "Reply cards"; host `cards/connect.rs`): an agent needs an app the owner has not given
// it, and the owner connects it with one tap. A grant is one tap; a sign-in opens the app's own page in the system
// sign-in sheet and the card settles by itself. No token or key is shown, kept or logged here: a key app's fields
// go to the computer in one call and are dropped.

/// What the card calls. The chat's and Your turn's are each the store's (`BotStore.connectActions`).
public struct ConnectActions {
    /// The computer's name, for "<name> is offline".
    public var computer: String?
    /// One tap, plan grant.
    public var grant: () -> Void
    /// Not now.
    public var deny: () -> Void
    public var start: () async throws -> ConnectStep
    /// Re-reads the app and settles the card; true once it is not waiting.
    public var check: () async throws -> Bool
    public var fields: (_ mode: String, _ values: [String: String]) async throws -> Void

    public init(computer: String?, grant: @escaping () -> Void, deny: @escaping () -> Void,
                start: @escaping () async throws -> ConnectStep, check: @escaping () async throws -> Bool,
                fields: @escaping (_ mode: String, _ values: [String: String]) async throws -> Void) {
        self.computer = computer
        self.grant = grant
        self.deny = deny
        self.start = start
        self.check = check
        self.fields = fields
    }

    public static var inert: ConnectActions {
        ConnectActions(computer: nil, grant: {}, deny: {}, start: { .done }, check: { false }, fields: { _, _ in })
    }
}

/// Where the tap-through is. The words of a card that is no longer waiting come from the entry, not from here.
enum ConnectPhase: Equatable {
    case waiting
    case connecting
    case fields(mode: String, [ComposioConnect.Field])
    case failed
    case offline
}

struct ConnectCardView: View {
    let entry: Entry
    let agentName: String
    var answering: String?
    let actions: ConnectActions
    /// The demo shots start in a phase; the real card starts waiting.
    var initial: ConnectPhase = .waiting

    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(\.scenePhase) private var scenePhase
    @State private var phase: ConnectPhase = .waiting
    @State private var started = false
    @State private var values: [String: String] = [:]
    @State private var sending = false
    @State private var fieldError: String?

    var body: some View {
        if let request = entry.data.connect {
            Group {
                if let done = ConnectWords.resolved(entry) {
                    resolvedRow(request, connected: done.connected, text: done.text)
                } else {
                    card(request)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.trailing, 40)
            .onAppear { if !started { started = true; phase = initial } }
            // Back from the browser or another app: one check settles a card that finished meanwhile.
            .onChange(of: scenePhase) { _, now in
                if now == .active, phase == .connecting { Task { await recheck() } }
            }
            .onDisappear { values.removeAll() }
        }
    }

    // MARK: rows

    private func resolvedRow(_ request: ConnectRequest, connected: Bool, text: String) -> some View {
        HStack(spacing: 10) {
            AppLogo(url: request.logo, name: request.title, size: 28)
            Text(request.title).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink).lineLimit(1)
            Spacer(minLength: 8)
            HStack(spacing: 6) {
                if connected { DoneMark().kithText(.secondary) }
                Text(text).kithText(.secondary).foregroundStyle(connected ? Palette.ink : Palette.muted)
            }
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 52)
        .background(Palette.panel, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private func card(_ request: ConnectRequest) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                AppLogo(url: request.logo, name: request.title, size: 46)
                VStack(alignment: .leading, spacing: 4) {
                    Text(ConnectWords.heading(request, agent: agentName)).kithText(.body).fontWeight(.semibold)
                        .foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
                    if !request.why.isEmpty {
                        Text(request.why).kithText(.secondary).foregroundStyle(Palette.ink2).lineLimit(2)
                    }
                }
            }
            Text(ConnectWords.caption(request, agent: agentName)).kithText(.secondary).foregroundStyle(Palette.muted)
            if case .fields(let mode, let list) = phase {
                form(mode: mode, list)
            } else {
                status(request)
            }
        }
        .padding(14)
        .background(Palette.panel, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private func status(_ request: ConnectRequest) -> some View {
        switch phase {
        case .connecting:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Connecting\u{2026}").kithText(.body).foregroundStyle(Palette.ink)
            }
            .frame(minHeight: 44, alignment: .leading)
        case .failed, .offline:
            Text(phase == .offline ? ConnectWords.offline(computer: actions.computer) : ConnectWords.failed(request))
                .kithText(.secondary).fontWeight(.medium).foregroundStyle(Palette.negative)
            buttons(primary: "Try again", request)
        default:
            buttons(primary: ConnectWords.primary(request), request)
        }
    }

    private func buttons(primary: String, _ request: ConnectRequest) -> some View {
        HStack(spacing: 8) {
            ConnectButton(title: "Not now", busy: answering == ConnectWords.denyOption) { actions.deny() }
                .disabled(answering != nil)
            ConnectButton(title: primary, primary: true, busy: answering == ConnectWords.connectOption) { tap(request) }
                .disabled(answering != nil)
        }
    }

    private func form(mode: String, _ list: [ComposioConnect.Field]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(list, id: \.name) { field in
                VStack(alignment: .leading, spacing: 4) {
                    Text(field.label + (field.required ? "" : " (optional)")).kithText(.label).foregroundStyle(Palette.muted)
                    let binding = Binding(get: { values[field.name] ?? "" }, set: { values[field.name] = $0 })
                    Group {
                        if field.secret { SecureField("", text: binding) } else { TextField("", text: binding) }
                    }
                    .textContentType(nil)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .privacySensitive(field.secret)
                    .kithText(.code)
                    .padding(.horizontal, 12)
                    .frame(minHeight: 44)
                    .background(Palette.background, in: RoundedRectangle(cornerRadius: KithRadius.rowTool + 4, style: .continuous))
                }
            }
            if let fieldError {
                Text(fieldError).kithText(.secondary).fontWeight(.medium).foregroundStyle(Palette.negative)
            }
            HStack(spacing: 8) {
                ConnectButton(title: "Not now") { values.removeAll(); actions.deny() }.disabled(sending || answering != nil)
                ConnectButton(title: "Connect", primary: true, busy: sending) { send(mode: mode, list) }
                    .disabled(sending || answering != nil || list.contains { $0.required && (values[$0.name] ?? "").isEmpty })
            }
        }
    }

    // MARK: acting

    private func tap(_ request: ConnectRequest) {
        // A second tap while the first is on its way does nothing.
        guard phase != .connecting, answering == nil else { return }
        if request.grants {
            actions.grant()
        } else {
            Task { await begin() }
        }
    }

    private func begin() async {
        phase = .connecting
        do {
            switch try await actions.start() {
            case .signIn(let url): await signIn(url)
            case .fields(let mode, let list): phase = list.isEmpty ? .failed : .fields(mode: mode, list)
            case .done: break
            }
        } catch {
            phase = Self.failure(error)
        }
    }

    /// The system sign-in sheet. Closing it is not an error: one check reads whether the app got connected, and a card
    /// that did not settle goes back to waiting. While it is open the card is checked now and then, so it settles on
    /// its own and the sheet closes behind it.
    private func signIn(_ url: URL) async {
        let session = Task { @MainActor in
            do {
                _ = try await webAuthenticationSession.authenticate(using: url, callbackURLScheme: AppEnvironment.current.urlScheme,
                                                                     preferredBrowserSession: .shared)
            } catch {}
        }
        let poll = Task { @MainActor in
            // Bounded: three minutes at most.
            for _ in 0..<60 {
                try? await Task.sleep(for: .seconds(3))
                if Task.isCancelled { return }
                if (try? await actions.check()) == true { session.cancel(); return }
            }
        }
        await session.value
        poll.cancel()
        await recheck(closed: true)
    }

    /// One check. Resolved cards re-render from the entry; otherwise a closed sheet goes back to waiting.
    private func recheck(closed: Bool = false) async {
        do {
            if try await actions.check() { return }
            if closed || phase == .connecting { phase = .waiting }
        } catch {
            phase = closed ? .waiting : Self.failure(error)
        }
    }

    private func send(mode: String, _ list: [ComposioConnect.Field]) {
        guard !sending else { return }
        sending = true
        fieldError = nil
        let sent = values.mapValues { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        Task {
            do {
                try await actions.fields(mode, sent)
                values.removeAll()
            } catch {
                // Stay open with the fields as typed, so a retry is one tap.
                fieldError = error.localizedDescription
            }
            sending = false
        }
    }

    static func failure(_ error: Error) -> ConnectPhase {
        (error as? HostError)?.isTransient == true ? .offline : .failed
    }
}

private struct ConnectButton: View {
    let title: String
    var primary = false
    var busy = false
    let action: () -> Void
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Text(title).kithText(.body).fontWeight(.semibold).lineLimit(1)
                if busy { ProgressView().controlSize(.mini) }
            }
            .foregroundStyle(primary ? Palette.background : Palette.ink)
            .frame(maxWidth: .infinity, minHeight: 44)
            .padding(.horizontal, 12)
            .background(primary ? Palette.ink : Palette.background.opacity(0.85),
                        in: RoundedRectangle(cornerRadius: KithRadius.rowTool + 4, style: .continuous))
            .opacity(enabled ? 1 : 0.4)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}
