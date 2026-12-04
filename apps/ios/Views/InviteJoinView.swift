import KithKit
import KithUI
import Observation
import SwiftUI

/// The invitee opening `kith://invite?...`: runs the join and keeps the state the sheet shows.
@MainActor
@Observable
final class InviteJoinModel: Identifiable {
    let link: InviteLink
    private(set) var state: InviteJoinState
    /// The invite itself. The join runs only after the person signed in: signing in is the accept.
    let preview: InvitePreviewModel
    private(set) var accepted = false
    @ObservationIgnored private var task: Task<Void, Never>?
    private unowned let app: AppStore

    nonisolated var id: String { link.inviteId }

    init(link: InviteLink, app: AppStore, previews: (any InvitePreviewProvider)? = nil) {
        self.link = link
        self.app = app
        preview = InvitePreviewModel(link: link, provider: previews ?? CloudInvitePreviewProvider(baseURL: app.account.cloudURL))
        state = InviteJoinState(.joining, computerId: link.computerId)
    }

    /// Signing in (or "Join", when already signed in) is the accept: from here the join runs. Doing it twice does nothing more.
    func accept() {
        accepted = true
        start()
    }

    /// Runs the join, or runs it again after it stopped; one run at a time. Not before the person accepted.
    func start() {
        guard accepted, task == nil else { return }
        task = Task { [weak self] in
            guard let self else { return }
            await InviteJoin.run(link, deps: AppInviteDeps(app: app)) { self.state = $0 }
            task = nil
        }
    }

    func cancel() {
        task?.cancel()
        task = nil
    }
}

/// The join's dependencies, read from the app when asked: signing in swaps the account's stores for new ones.
@MainActor
private struct AppInviteDeps: InviteJoinDeps {
    let app: AppStore

    /// Signed in, and the app has moved to that account's stores.
    var isSignedIn: Bool { app.account.isSignedIn && app.accounts.accountId == app.account.userID && app.cloud != nil }

    func waitForSignIn() async throws {
        while !isSignedIn {
            try Task.checkCancellation()
            try await Task.sleep(for: .milliseconds(300))
        }
    }

    func accept(inviteId: String, proof: String) async throws -> InviteAccepted {
        try await app.accounts.acceptInvite(inviteId: inviteId, proof: proof)
    }

    func keep(_ invite: StoredInvite, for computer: ComputerID) throws {
        try app.accounts.keepInvite(invite, for: computer)
    }

    func requestAccess(_ computer: ComputerID) async throws -> Bool {
        try await app.accounts.askToJoin(computer)
    }

    func connect(_ computer: ComputerID) async throws -> (any InviteHost)? {
        try await app.accounts.connection(to: computer)
    }
}

/// The invite sheet: the invite itself, then the join once the person has signed in (signing in is the accept), then the chat.
struct InviteJoinView: View {
    let model: InviteJoinModel
    @Environment(AccountStore.self) private var accounts
    @Environment(AccountSession.self) private var account
    @Environment(AppStore.self) private var app
    @Environment(\.dismissModal) private var dismiss

    private var state: InviteJoinState { model.state }
    /// The owner's name, never the computer's.
    private var owner: String {
        model.preview.preview.map { $0.inviterName }.flatMap { $0.isEmpty ? nil : $0 } ?? "the owner"
    }

    var body: some View {
        Group {
            if model.accepted {
                progressBody
            } else {
                InvitePreviewView(model: model.preview, signedIn: account.isSignedIn, join: { model.accept() })
                    .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Invitation") }
            }
        }
        .onChange(of: account.isSignedIn) { _, signedIn in
            if case .problem = model.preview.phase { return }
            if InviteJoin.shouldStart(signedIn: signedIn, started: model.accepted) { model.accept() }
        }
    }

    private var progressBody: some View {
        VStack(spacing: 24) {
            switch state.step {
            case .failed:
                Image(systemName: "exclamationmark.triangle").font(.system(size: 44)).foregroundStyle(Palette.danger).padding(.top, 32)
                Text("Couldn't join").font(.title3.weight(.semibold)).foregroundStyle(Palette.text)
                Text(state.message ?? "Couldn't join.").font(.subheadline).foregroundStyle(Palette.danger).multilineTextAlignment(.center)
                Button("Try again") { model.start() }.buttonStyle(.secondary)
            case .done:
                Spinner().padding(.top, 32)
                Text(owner == "the owner" ? "You're in" : "\(owner) let you in").font(.title3.weight(.semibold)).foregroundStyle(Palette.text)
                Text("Opening Kith…").font(.subheadline).foregroundStyle(Palette.secondary)
            case .waiting:
                InviteWaitView(owner: owner, code: code, items: model.preview.preview?.items ?? [])
            default:
                if let code {
                    InviteWaitView(owner: owner, code: code, items: model.preview.preview?.items ?? [])
                } else {
                    Spinner().padding(.top, 32)
                    Text("Joining…").font(.subheadline).foregroundStyle(Palette.secondary)
                }
            }
            Spacer()
        }
        .padding(24)
        .frame(maxWidth: .infinity)
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Invitation") }
        .task { model.start() }
        .task(id: state.step) { if state.step == .done { await land() } }
    }

    /// Opens the room the invite seated the person in, else the first agent shared with them, and asks about
    /// notifications there. The room and agents arrive just after the join, so this waits a few seconds for them.
    private func land() async {
        guard let id = state.computerId else { dismiss(); return }
        var target: String?
        for _ in 0..<14 {
            if let store = accounts.store(for: id),
               let found = InviteLanding.botId(items: model.preview.preview?.items ?? [], rooms: Array(store.myRooms.values),
                                               bots: Array(store.bots.values), granted: store.hello?.grantedAgents ?? []) {
                target = found
                break
            }
            try? await Task.sleep(for: .milliseconds(300))
            if Task.isCancelled { return }
        }
        if let target { accounts.selection = BotReference(accountId: accounts.accountId, computerId: id, botId: target) }
        app.landedFromInvite(owner: owner, agent: model.preview.preview?.items.first?.name ?? "An agent")
        dismiss()
    }

    /// This device's six digits while its request is pending (the step is `asking`, then `connecting` while it waits).
    private var code: String? {
        guard state.step == .asking || state.step == .connecting || state.step == .waiting else { return nil }
        return state.computerId.flatMap { accounts.pendingAccess[$0]?.code }
    }
}

/// Waiting for the owner's yes. The code line stays until the host proves the address by itself.
struct InviteWaitView: View {
    let owner: String
    let code: String?
    var items: [InvitePreviewItem] = []

    var body: some View {
        VStack(spacing: 20) {
            InviteHero(items: items, scale: 0.8)
            Text("Almost in").font(.title2.weight(.semibold)).foregroundStyle(Palette.text)
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "clock").font(.system(size: 16, weight: .medium)).foregroundStyle(Palette.secondary)
                    .frame(width: 34, height: 34).background(Palette.panel, in: Circle())
                VStack(alignment: .leading, spacing: 6) {
                    Text("Waiting on \(owner)").font(.system(size: 15, weight: .semibold)).foregroundStyle(Palette.text)
                    Text("\(owner) gets a card with your name and sign-in to let you in.")
                        .font(.subheadline).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true)
                    if let code {
                        // TODO(D2): remove this code once the host's address proof ships; the owner then stops comparing digits.
                        Text(InviteJoin.waitCodeLabel(owner: owner)).font(.footnote).foregroundStyle(Palette.tertiary).padding(.top, 6)
                        Text(InviteJoin.waitCodeDigits(code))
                            .font(.system(size: 22, weight: .medium, design: .monospaced)).foregroundStyle(Palette.text)
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.background, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
            Text("You can close this. Kith opens by itself when \(owner) says yes.")
                .font(.footnote).foregroundStyle(Palette.tertiary).multilineTextAlignment(.center)
        }
    }
}

/// "New chat" on a computer joined by invite: the person picks an agent they were given, and the computer makes their chat.
struct NewChatSheet: View {
    let store: BotStore
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismissModal) private var dismiss
    @State private var typed = ""
    @State private var busy = false
    @State private var error: String?

    /// The agents of chats this person already has. The computer has no call that lists what was granted, so a new
    /// agent is typed by name.
    private var known: [String] {
        Array(Set(store.bots.values.compactMap(\.hqAgent).filter { !$0.isEmpty })).sorted()
    }

    /// What the computer says was granted; nil from a host that doesn't say (then the fallback below).
    private var granted: [GrantedAgent]? { store.hello?.grantedAgents }

    var body: some View {
        CardForm {
            if let granted {
                CardSection("Your agents", footer: granted.isEmpty ? "\(store.hostName) hasn't given you an agent yet." : nil) {
                    ForEach(granted) { item in
                        Button { Task { await start(item.agent) } } label: {
                            HStack {
                                Label(item.title, systemImage: "bubble.left")
                                Spacer()
                                Text(item.role.title).font(.subheadline).foregroundStyle(Palette.secondary)
                            }
                            .foregroundStyle(Palette.text)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(busy)
                    }
                }
                if let error { Text(error).font(.footnote).foregroundStyle(Palette.danger) }
            } else {
                fallback
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("New chat") }
    }

    @ViewBuilder private var fallback: some View {
        Group {
            if !known.isEmpty {
                CardSection("Your agents") {
                    ForEach(known, id: \.self) { agent in
                        Button { Task { await start(agent) } } label: {
                            Label(agent, systemImage: "bubble.left").foregroundStyle(Palette.text)
                                .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(busy)
                    }
                }
            }
            CardSection("Another agent", footer: "Type the name of an agent \(store.hostName) gave you.") {
                TextField("Agent name", text: $typed)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.go)
                    .onSubmit { Task { await start(typed) } }
            }
            if let error {
                Text(error).font(.footnote).foregroundStyle(Palette.danger)
            }
            Button {
                Task { await start(typed) }
            } label: {
                ZStack {
                    Text("Start chat").opacity(busy ? 0 : 1)
                    if busy { Spinner(size: 18) }
                }
                .frame(maxWidth: .infinity, minHeight: 28)
            }
            .buttonStyle(.primary)
            .disabled(busy || typed.trimmingCharacters(in: .whitespaces).isEmpty)
        }
    }

    private func start(_ agent: String) async {
        let agent = agent.trimmingCharacters(in: .whitespaces)
        guard !busy, !agent.isEmpty else { return }
        busy = true
        error = nil
        defer { busy = false }
        do {
            let bot = try await store.startChat(agent: agent)
            accounts.selection = BotReference(accountId: accounts.accountId, computerId: store.computer.id, botId: bot.id)
            dismiss()
        } catch {
            // The computer's own words, such as "Chatting with agents isn't open to guests and members yet."
            self.error = error.localizedDescription
        }
    }
}
