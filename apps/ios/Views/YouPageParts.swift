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
            CardSection("Asking to connect", footer: "Approve only if the code matches the one on the device.") {
                ForEach(store.accessRequests) { request in
                    AccessRequestRow(request: request, name: requester(request), busy: answering.contains(request.id),
                                     approve: { answer(request, approve: true) }, deny: { answer(request, approve: false) })
                }
            }
        }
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
                Text("Waiting for the code…").font(.subheadline).foregroundStyle(Palette.secondary)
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

/// Your bots (bots from Grok and other apps that ask the agents you pick): the You page.
struct YourBotsSection: View {
    let store: BotStore
    @Binding var botSheet: BotSheetTarget?

    private var guests: BotGuestStore { store.botGuests }

    var body: some View {
        if !guests.unsupported {
            CardSection(footer: "Bots from Grok and other apps can ask the agents you pick, and never act as you.") {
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

/// You > Your bots: the bots of other apps that ask the agents the owner picks.
struct YourBotsPage: View {
    let store: BotStore
    @State private var botSheet: BotSheetTarget?

    var body: some View {
        CardForm {
            YourBotsSection(store: store, botSheet: $botSheet)
        }
        .background(Palette.background)
        .refreshable { await store.botGuests.refresh() }
        .task { await store.botGuests.refresh() }
        .botSheets($botSheet, viewer: .owner)
    }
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
                CardSection("Your bots", footer: "Bots from Grok and other apps can ask the agents you were given, and never act as you.") {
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
/// The `-kithDemoScreens bots-*` shots: each bot sheet over the demo account.
struct DemoBotScreen: View {
    let store: BotStore
    let screen: String

    private var sam: HostPerson { HostPerson(personId: "sam", name: "Sam", agents: ["ada": .member, "remy": .guest], joined: true) }

    var body: some View {
        let people = PeopleStore.demo()
        switch screen {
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
