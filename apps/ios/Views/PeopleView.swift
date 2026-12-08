import KithKit
import KithUI
import LocalAuthentication
import SwiftUI

/// The agents the owner has on a computer, which an invite can offer. Their own bots only: a chat an invited person has
/// is theirs and doesn't make a new agent.
@MainActor
func agentsOffered(on store: BotStore, plus extra: some Sequence<String> = [String]()) -> [String] {
    Array(Set(store.bots.values.compactMap(\.hqAgent).filter { !$0.isEmpty }).union(extra)).sorted()
}

/// The people, their agents and roles, what is waiting to be accepted, and the way to invite someone.
struct PeopleView: View {
    let people: PeopleStore
    let store: BotStore
    @State private var inviting = false
    @State private var editing: HostPerson?
    @State private var showActivity = false
    @State private var botSheet: BotSheetTarget?

    private var guests: BotGuestStore { store.botGuests }

    var body: some View {
        CardForm {
            if let error = people.error {
                Text(error).font(.footnote).foregroundStyle(Palette.danger)
            }
            AccessRequestsSection(store: store, name: { people.person($0)?.name })
            CardSection("People", footer: people.people.isEmpty
                        ? "Nobody yet. They sign in to Kith with their own account, so you can see who did what."
                        : "Members and guests can only use the agents you pick. Tap a person to change that.") {
                if let gone = people.removed {
                    RemovedRow(name: gone.name, busy: people.busy,
                               undo: { Task { await people.restore(gone.personId) } }, dismiss: { people.dismissRemoved() })
                }
                ForEach(people.people) { person in
                    if person.revoked {
                        PersonRow(person: person, restore: { Task { await people.restore(person.personId) } }, busy: people.busy)
                    } else {
                        Button { editing = person } label: { PersonRow(person: person) }
                            .buttonStyle(.plain)
                    }
                    // That person's bots, as rows under them.
                    ForEach(botGuestRows(of: person, in: guests)) { guest in
                        BotGuestRow(bot: guest, viewer: .owner, store: store, indent: 20,
                                    open: { botSheet = BotSheetTarget(store: store, kind: .detail($0)) },
                                    newLink: { bot in Task { if let next = await BotSheetTarget.newLink(for: bot, on: store) { botSheet = next } } })
                    }
                }
                Button { inviting = true } label: {
                    Label("Invite a person", systemImage: "plus")
                        .foregroundStyle(Palette.accent)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }

            YourBotsSection(store: store, botSheet: $botSheet)

            let pending = people.pending
            if !pending.isEmpty {
                CardSection("Waiting to join", footer: "Single use. Revoke a link to cancel it.") {
                    ForEach(pending) { invite in
                        PendingInviteRow(invite: invite, name: people.person(invite.personId)?.name ?? invite.personId) {
                            Task { await people.revokeInvite(invite.inviteId) }
                        }
                    }
                }
            }

            CardSection {
                Button { showActivity = true } label: {
                    LinkRow { Label("Activity", systemImage: "list.bullet.rectangle") }
                }
                .buttonStyle(.plain)
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("People") }
        .refreshable { await people.load(); await guests.refresh() }
        .task { await people.load(); await guests.refresh() }
        .botSheets($botSheet, viewer: .owner)
        .kithSheet(isPresented: $inviting) { InviteSheet(store: store, people: people) }
        .kithSheet(item: $editing) { person in PersonPageView(personId: person.personId, people: people, store: store) }
        .kithSheet(isPresented: $showActivity) { ActivitySheet(people: people) }
    }
}

/// Members' new devices asking to connect, with Approve (behind Face ID) and Deny. Shows nothing when none ask.
struct AccessRequestsSection: View {
    let store: BotStore
    /// A person's name from their id, when known.
    let name: (String) -> String?
    @State private var answering: Set<String> = []
    @State private var answerError: String?

    private func requester(_ request: MemberAccessRequest) -> String {
        request.personId.flatMap(name) ?? request.email ?? "Someone you invited"
    }

    /// Approving lets a new device in, so it asks for Face ID (or the passcode) first; Deny doesn't.
    private func answer(_ request: MemberAccessRequest, approve: Bool) {
        Task {
            answerError = nil
            if approve, !(await ownerConfirms("Let \(requester(request))'s \(request.deviceName) use \(store.hostName)")) { return }
            answering.insert(request.id)
            answerError = await store.decideAccessRequest(request, approve: approve)
            answering.remove(request.id)
        }
    }

    var body: some View {
        if let answerError {
            Text(answerError).font(.footnote).foregroundStyle(Palette.danger)
        }
        if !store.accessRequests.isEmpty {
            CardSection("Asking to connect", footer: "Approve only if the code matches the one on their screen.") {
                ForEach(store.accessRequests) { request in
                    AccessRequestRow(request: request, name: requester(request), busy: answering.contains(request.id),
                                     approve: { answer(request, approve: true) }, deny: { answer(request, approve: false) })
                }
            }
        }
    }
}

/// Your bots (bots from Grok and other apps that ask the agents you pick): the People screen and Sharing > More.
struct YourBotsSection: View {
    let store: BotStore
    @Binding var botSheet: BotSheetTarget?

    private var guests: BotGuestStore { store.botGuests }

    var body: some View {
        if !guests.unsupported {
            CardSection("Your bots", footer: "Bots from Grok and other apps can ask the agents you pick. They never act as you.") {
                ForEach(BotGuestStore.live(guests.mine)) { bot in
                    BotGuestRow(bot: bot, viewer: .owner, store: store,
                                open: { botSheet = BotSheetTarget(store: store, kind: .detail($0)) },
                                newLink: { bot in Task { if let next = await BotSheetTarget.newLink(for: bot, on: store) { botSheet = next } } })
                }
                Button { botSheet = .invite(on: store) } label: {
                    Label("Invite a bot", systemImage: "plus")
                        .foregroundStyle(Palette.accent)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                if !guests.mine.isEmpty { BotsCapRow(store: store) }
                EndedBots(bots: BotGuestStore.ended(guests.mine), viewer: .owner, store: store)
            }
        }
    }
}

/// The bots under one person: live ones, then ended ones (which the Your bots section folds).
@MainActor private func botGuestRows(of person: HostPerson, in guests: BotGuestStore) -> [BotGuest] {
    guests.bots(of: person.personId).filter { !$0.state.isEnded }
}

/// "Sam was removed. Undo", until the owner does something else.
private struct RemovedRow: View {
    let name: String
    let busy: Bool
    let undo: () -> Void
    let dismiss: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Text("\(name) was removed.").font(.subheadline).foregroundStyle(Palette.secondary)
            Spacer()
            Button("Undo", action: undo)
                .buttonStyle(.plain)
                .foregroundStyle(Palette.accent)
                .disabled(busy)
            Button(action: dismiss) { Image(systemName: "xmark").foregroundStyle(Palette.tertiary) }
                .buttonStyle(.plain)
                .accessibilityLabel("Dismiss")
        }
    }
}

private struct PersonRow: View {
    let person: HostPerson
    /// Set on a revoked person's row: its Restore access button.
    var restore: (() -> Void)?
    var busy = false

    var body: some View {
        if let restore {
            HStack(spacing: 12) {
                content
                Spacer()
                Button("Restore access", action: restore)
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.accent)
                    .disabled(busy)
            }
        } else {
            LinkRow { content }
        }
    }

    private var content: some View {
        HStack(spacing: 12) {
            SkyPatch(id: person.personId, size: 30)
            VStack(alignment: .leading, spacing: 2) {
                Text(person.name).font(.body.weight(.semibold))
                Text(roomsLine).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
                Text(deviceLine).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(1)
            }
        }
    }

    /// "Teammate · Launch, Ship room": their role, then the rooms shared with them.
    private var roomsLine: String {
        let role = person.agents.values.contains(.member) ? "Teammate" : "Guest"
        return person.projects.isEmpty ? role : "\(role) · \(person.projects.joined(separator: ", "))"
    }

    private var deviceLine: String {
        if person.revoked { return "Access revoked" }
        guard person.joined else { return person.openInvites > 0 ? "Hasn't joined yet" : "Not joined" }
        let count = person.devices.count
        let devices = count == 1 ? "1 device" : "\(count) devices"
        if person.devices.contains(where: { $0.connected == true }) { return "\(devices) · online now" }
        return person.lastSeen.map { "\(devices) · last seen \(RelativeTime.day($0))" } ?? devices
    }
}

/// Face ID, Touch ID or the passcode; false when cancelled or this iPhone has none set up.
@MainActor
func ownerConfirms(_ reason: String) async -> Bool {
    let context = LAContext()
    guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else { return false }
    return (try? await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) ?? false
}

/// A member's new device: who, what it is, its code, and the answer buttons (Approve once it showed its code).
struct AccessRequestRow: View {
    let request: MemberAccessRequest
    let name: String
    let busy: Bool
    let approve: () -> Void
    let deny: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
                Text(request.deviceName).font(.subheadline).foregroundStyle(Palette.secondary)
            }
            if let code = request.spacedCode {
                Text(code).font(.title2.monospacedDigit().weight(.semibold)).foregroundStyle(Palette.text)
                    .accessibilityLabel("Code \(code)")
            } else {
                Text("Waiting for their code…").font(.subheadline).foregroundStyle(Palette.secondary)
            }
            HStack(spacing: 16) {
                Button("Approve", action: approve)
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.accent)
                    .disabled(busy || request.code == nil)
                Button("Deny", action: deny)
                    .buttonStyle(.plain)
                    .foregroundStyle(Palette.danger)
                    .disabled(busy)
                if busy { ProgressView() }
            }
        }
    }
}

private struct PendingInviteRow: View {
    let invite: HostInvite
    let name: String
    let revoke: () -> Void

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
                Text("Expires \(invite.expiry.formatted(.relative(presentation: .named)))")
                    .font(.subheadline).foregroundStyle(Palette.secondary)
            }
            Spacer()
            Button("Revoke", action: revoke)
                .buttonStyle(.plain)
                .foregroundStyle(Palette.danger)
        }
    }
}

// MARK: - activity

struct ActivitySheet: View {
    let people: PeopleStore

    var body: some View {
        CardForm {
            CardSection("Activity", footer: people.audit.isEmpty ? "Nothing yet. What people ask this computer to do shows here for 90 days." : nil) {
                ForEach(people.audit) { row in
                    HStack(alignment: .firstTextBaseline) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(name(row.personId)) · \(row.method)").foregroundStyle(Palette.text)
                            Text(row.time.formatted(date: .abbreviated, time: .shortened))
                                .font(.caption).foregroundStyle(Palette.tertiary)
                        }
                        Spacer()
                        Text(row.allowed ? "Allowed" : "Denied")
                            .font(.subheadline)
                            .foregroundStyle(row.allowed ? Palette.secondary : Palette.danger)
                    }
                }
            }
            if let error = people.error {
                Text(error).font(.footnote).foregroundStyle(Palette.danger)
            }
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Activity") }
        .refreshable { await people.loadAudit() }
        .task { await people.loadAudit() }
    }

    private func name(_ id: String) -> String { people.person(id)?.name ?? id }
}

/// Settings → Your bots: for an invited person, the bots they invited to the computers they are members of. Shown
/// only where the computer answers `myBots`.
struct BotsSection: View {
    let stores: [BotStore]
    @State private var showing = false

    private var shown: [BotStore] { stores.filter { !$0.botGuests.unsupported && $0.botGuests.loaded } }

    var body: some View {
        Group {
            if !shown.isEmpty {
                let count = shown.reduce(0) { $0 + BotGuestStore.live($1.botGuests.bots).count }
                CardSection("Your bots", footer: "Bots from Grok and other apps can ask the agents you were given. They never act as you.") {
                    Button { showing = true } label: {
                        LinkRow {
                            Label(count == 0 ? "Invite a bot" : count == 1 ? "1 bot" : "\(count) bots",
                                  systemImage: "bubble.left.and.bubble.right")
                        }
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .kithSheet(isPresented: $showing) { BotsView(stores: shown) }
    }
}

#if DEBUG
/// The `-kithDemoScreens bots-*` shots: each People and bot sheet over the demo account.
struct DemoBotScreen: View {
    let store: BotStore
    let screen: String

    private var sam: HostPerson { HostPerson(personId: "sam", name: "Sam", agents: ["ada": .member, "remy": .guest], joined: true) }

    var body: some View {
        let people = PeopleStore.demo()
        switch screen {
        case "bots-people": PeopleView(people: people, store: store).task { await people.load() }
        case "bots-edit": PersonPageView(personId: sam.personId, people: people, store: store)
        case "bots-invite": InviteBotSheet(store: store)
        case "bots-result": InviteBotSheet(store: store, result: InviteBotSheet.Result(
            invite: CreatedBotInvite(botId: "bg", inviteId: "bi", expiresAt: Int64((Date.now.timeIntervalSince1970 + 3_600) * 1000),
                                     link: "https://kith.example/b/demo", kithLink: nil,
                                     share: "Install the Kith client, then join my Kith computer. This link works once and expires in 1 hour.\n\n  curl -fsSL https://example.invalid/install-guest.sh | sh\n  kith join 'https://kith.example/b/demo#t=demo'\n\nAfterwards ask my agents with:  kith ask @ada \"your question\"\nRun `kith --help` for the rest.\n"),
            name: "Rex", provider: "grok"))
        case "bots-detail", "bots-remove", "botguest-detail":
            if let bot = store.botGuests.bot("bg_act") { BotDetailView(bot: bot, viewer: .owner, store: store, askRemove: screen == "bots-remove") }
        case "bots-settings", "bots-empty":
            // Your bots as P1 pushes it from You: pushed (`root: false`), so the "+" shows (a sheet root has Close there).
            NavigationStack { BotsView(stores: [store], root: false) }
        case "bots-page":
            // The invitee's page for a bot, pushed from Your bots (Back "Your bots").
            if let bot = store.botGuests.bot("bg_act") { NavigationStack { BotDetailView(bot: bot, viewer: .invitee, store: store, root: false) } }
        default: EmptyView()
        }
    }
}
#endif
