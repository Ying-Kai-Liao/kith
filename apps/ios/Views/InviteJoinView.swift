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
    /// The account has no name of its own: "What's your name?" comes before the join (`NameStepView`).
    private(set) var askingName = false
    @ObservationIgnored private var askingFor: String?
    /// The account is being read before asking; a second tap on Join waits for it.
    @ObservationIgnored private var checkingName = false
    /// The account that tapped Join (or signed in from the sheet, which is the same). The join is only ever its own.
    @ObservationIgnored private var acceptedBy: String?
    private(set) var screen: InviteScreen = .joining
    /// Set by the sheet's own sign-in buttons; without it a sign-in (a restored session) joins nothing.
    @ObservationIgnored var wish = InviteJoinWish()
    @ObservationIgnored private var task: Task<Void, Never>?
    /// Shows the waiting screen when asking or connecting takes long.
    @ObservationIgnored private var slow: Task<Void, Never>?
    private unowned let app: AppStore

    nonisolated var id: String { link.inviteId }

    init(link: InviteLink, app: AppStore, previews: (any InvitePreviewProvider)? = nil) {
        self.link = link
        self.app = app
        preview = InvitePreviewModel(link: link, provider: previews ?? CloudInvitePreviewProvider(baseURL: app.account.cloudURL))
        state = InviteJoinState(.joining, computerId: link.computerId)
    }

    /// Signing in from the sheet (or "Join", when already signed in) is the accept: from here the join runs, after a
    /// name when the account has none. Doing it twice does nothing more.
    func accept() {
        wish = InviteJoinWish()
        guard !checkingName, !askingName else { return }
        // A name in hand needs no wait; else the account is read again first, as another device may have named it.
        guard app.account.needsName else { return join() }
        checkingName = true
        let asked = app.account.userID
        Task {
            await app.account.refreshUser()
            checkingName = false
            guard app.account.userID == asked else { return }
            guard app.account.needsName else { return join() }
            askingFor = asked
            askingName = true
        }
    }

    /// The typed name is saved in the account: now the invite is accepted.
    func nameSaved() {
        guard askingName, app.account.userID == askingFor else { return }
        askingName = false
        join()
    }

    private func join() {
        accepted = true
        acceptedBy = app.account.userID
        start()
    }

    /// Runs the join, trying again while it waits, or runs it again after it stopped; one run at a time. Not before the
    /// person accepted.
    func start() {
        guard accepted, task == nil else { return }
        task = Task { [weak self] in
            guard let self else { return }
            await InviteJoin.keepTrying(link, account: acceptedBy, deps: AppInviteDeps(app: app)) { self.show($0) }
            // A cancelled run must not clear the one started after it.
            if !Task.isCancelled { task = nil }
        }
    }

    private func show(_ new: InviteJoinState) {
        if new.step == .otherAccount { return reset() }
        state = new
        screen = InviteJoin.screen(for: new.step, after: screen, asking: .zero)
        guard new.step == .asking || new.step == .connecting else { return stopTimer() }
        guard slow == nil else { return }
        slow = Task { [weak self] in
            try? await Task.sleep(for: InviteJoin.longAsk)
            guard let self, !Task.isCancelled else { return }
            screen = InviteJoin.screen(for: state.step, after: screen, asking: InviteJoin.longAsk)
        }
    }

    private func stopTimer() {
        slow?.cancel()
        slow = nil
    }

    /// Back to the invite, as before the person accepted: another account has to tap Join itself.
    func reset() {
        cancel()
        accepted = false
        askingName = false
        acceptedBy = nil
        wish = InviteJoinWish()
        state = InviteJoinState(.joining, computerId: link.computerId)
        screen = .joining
    }

    /// Another account signed in while the join ran or waited: back to the invite at once, not at the next try.
    func accountChanged(to id: String?) {
        if accepted, let id, let acceptedBy, id != acceptedBy { reset() }
        if askingName, id != askingFor { reset() }
    }

    func cancel() {
        task?.cancel()
        task = nil
        stopTimer()
    }
}

/// The join's dependencies, read from the app when asked: signing in swaps the account's stores for new ones.
@MainActor
struct AppInviteDeps: InviteJoinDeps {
    let app: AppStore

    /// Signed in, and the app has moved to that account's stores.
    var account: String? { app.accounts.accountId == app.account.userID && app.cloud != nil ? app.account.userID : nil }

    func waitForSignIn() async throws {
        while account == nil {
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

/// The invite sheet: the invite itself, then the join once the person has signed in from it (signing in is the accept),
/// then the chat.
struct InviteJoinView: View {
    let model: InviteJoinModel
    @Environment(AccountStore.self) private var accounts
    @Environment(AccountSession.self) private var account
    @Environment(AppStore.self) private var app
    @Environment(\.dismissModal) private var dismiss

    @State private var changingPhoto = false

    private var state: InviteJoinState { model.state }
    /// The owner's name, never the computer's.
    private var owner: String {
        model.preview.preview.map { $0.inviterName }.flatMap { $0.isEmpty ? nil : $0 } ?? "the owner"
    }

    var body: some View {
        Group {
            if model.accepted, state.step == .failed, InvitePreviewModel.refusedAsUsed(state.message) {
                InviteOtherAccountView(
                    items: model.preview.preview?.items ?? [], photos: model.preview.preview?.photos == true,
                    inviter: owner == "the owner" ? nil : owner,
                    email: account.email, error: account.errorMessage)
                    .onAppear { account.errorMessage = nil }
                    // Switching accounts leaves `isSignedIn` as it was; only the id changes.
                    .onChange(of: account.userID) { _, id in if id != nil { model.reset() } }
            } else if model.askingName {
                nameStep
            } else if model.accepted {
                progressBody
            } else {
                InvitePreviewView(model: model.preview, signedIn: account.isSignedIn, join: { model.accept() })
                    .environment(\.signInReport, SignInReport(
                        started: { model.wish.signInTapped() },
                        ended: { model.wish.signInEnded(signedIn: $0, busy: $1) }))
            }
        }
        .onChange(of: account.userID) { _, id in model.accountChanged(to: id) }
        .onChange(of: account.isSignedIn) { _, signedIn in
            // A used invite waits for the person's tap on Join: it may not be theirs.
            var used = false
            if case .problem = model.preview.phase { used = true }
            if InviteJoin.shouldStart(signedIn: signedIn, started: model.accepted, wished: model.wish.signingIn, used: used) {
                model.accept()
            }
        }
    }

    private var nameStep: some View {
        let room = model.preview.preview?.items.first { $0.kind == .room }?.name
        // False while the preview is loading; the typed name stays when it arrives.
        let photos = room != nil && model.preview.preview?.photos == true
        let inviter = owner == "the owner" ? nil : owner
        return NameStepView(subtitle: NameStepWords.subtitle(owner: inviter, room: room, photos: photos), button: NameStepWords.join(room: room),
                            footer: NameStepWords.email(owner: inviter), photos: photos, photo: account.ownPhotoURL, seed: account.userID ?? "you",
                            changePhoto: { changingPhoto = true },
                            save: { name in
                                guard await account.setName(name) else { return false }
                                // The line under the title said the group sees the photo.
                                if NameStepWords.saysPhoto(room: room, photos: photos), let id = account.userID {
                                    SharedStore.Context(accountID: id).photoTold = true
                                }
                                model.nameSaved()
                                return true
                            })
            .sheet(isPresented: $changingPhoto) { ProfileImagePicker().environment(account) }
    }

    private var progressBody: some View {
        VStack(spacing: 24) {
            switch model.screen {
            case .failed:
                Image(systemName: "exclamationmark.triangle").font(.system(size: 44)).foregroundStyle(Palette.danger).padding(.top, 32)
                Text("Couldn't join").font(.title3.weight(.semibold)).foregroundStyle(Palette.text)
                Text(state.message ?? "Couldn't join.").font(.subheadline).foregroundStyle(Palette.danger).multilineTextAlignment(.center)
                Button("Try again") { model.start() }.buttonStyle(.secondary)
            case .done:
                Spinner().padding(.top, 32)
                Text("You're in").font(.title3.weight(.semibold)).foregroundStyle(Palette.text)
                Text("Opening Kith…").font(.subheadline).foregroundStyle(Palette.secondary)
            case .waiting:
                InviteWaitView(owner: owner == "the owner" ? nil : owner, items: model.preview.preview?.items ?? [])
            case .joining:
                Spinner().padding(.top, 32)
                Text("Joining…").font(.subheadline).foregroundStyle(Palette.secondary)
            }
            Spacer()
        }
        .padding(24)
        .frame(maxWidth: .infinity)
        .background(Palette.background)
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
}

/// The join is waiting on the owner's computer: it is off, or its owner has to let this device in. The sheet keeps trying.
struct InviteWaitView: View {
    /// Nil when the invite's preview didn't say.
    let owner: String?
    var items: [InvitePreviewItem] = []

    var body: some View {
        VStack(spacing: 20) {
            InviteHero(items: items, scale: 0.8)
            Text("Almost in").font(.title2.weight(.semibold)).foregroundStyle(Palette.text)
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "clock").font(.system(size: 16, weight: .medium)).foregroundStyle(Palette.secondary)
                    .frame(width: 34, height: 34).background(Palette.panel, in: Circle())
                VStack(alignment: .leading, spacing: 6) {
                    Text("Waiting for \(owner.map { "\($0)'s Mac" } ?? "the Mac you were invited to")")
                        .font(.system(size: 15, weight: .semibold)).foregroundStyle(Palette.text)
                    Text("It may be off, or \(owner ?? "the person who invited you") may need to let you in. Kith keeps trying.")
                        .font(.subheadline).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.background, in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
            Text("You can close this. Your agents show up in Chat once you're in.")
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
