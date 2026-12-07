import KithKit
import KithUI
import SwiftUI
import WidgetKit

/// You: what the profile picture opens. No header: three glance cards (People, Usage, Asks), then Usage and Routines, then the pages that already
/// exist (Computers, Keys, Extensions, Notifications, Voice, Widgets, Settings) in the order of the design. A person
/// invited to a computer sees only what is theirs: no Usage, Routines, Keys, Extensions, Voice or Widgets.
struct YouView: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(AccountSession.self) private var account
    @Environment(\.dismissModal) private var dismissModal
    @AppStorage("hiddenComputers") private var hiddenComputers = ""
    @State private var showAccount = false
    @State private var showUsage = false
    @State private var showBots = false
    /// The computer's people, for the names on a device waiting to connect.
    @State private var names: PeopleStore?
    @State private var showRoutines = false
    @State private var showComputers = false
    @State private var showVoice = false
    @State private var showWidgets = false
    @State private var showSettings = false
    @State private var showKeys = false
    @State private var showNotifications = false
    @State private var showClaudeAccount = false
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?

    /// A guest (joined computers by invite only) has no usage, extensions or widgets: those are the owner's.
    private var ownerThings: Bool { accounts.computers.isEmpty || !accounts.ownedComputers.isEmpty }

    /// Someone invited to a computer who owns none: their Claude account and agents are the owner's.
    private var inviteeOnly: Bool { !accounts.computers.isEmpty && accounts.ownedComputers.isEmpty }

    /// The owner's name, from the computer's rooms, the inviter's contact, or the computer.
    private var ownerName: String? {
        guard let store = accounts.computers.compactMap({ accounts.store(for: $0.id) }).first(where: { accounts.role(for: $0.computer.id) == .member }) else { return nil }
        let inviter = chats?.ready == true ? chats?.contacts.first { $0.role == .invitee }.map { PersonChatNames.display($0) } : nil
        return InviteeCrew.owner(roomOwner: store.myRooms.values.compactMap(\.ownerName).first, inviter: inviter, computerName: store.hostName)
    }

    /// Every computer you own: the asks come from all of them, as the Feed's Your turn does.
    private var ownedStores: [BotStore] { accounts.ownedComputers.compactMap { accounts.store(for: $0.id) } }

    /// An ask opens in its chat, landing on the entry; the page closes first so the chat is what the person sees.
    private func openAsk(_ store: BotStore, _ entry: Entry) {
        let ref = BotReference(accountId: accounts.accountId, computerId: store.computer.id, botId: entry.botId)
        dismissModal()
        Task {
            try? await Task.sleep(for: .milliseconds(450))
            store.focusEntry = .init(chat: entry.botId, entry: entry.id)
            app.openBot(ref)
        }
    }

    /// People are chats now: the card closes the page and the Chat list shows its People chip.
    private func openPeople() {
        dismissModal()
        Task {
            try? await Task.sleep(for: .milliseconds(450))
            app.showPeopleChat = true
            // A computer with no people to list never shows the chip; the ask must not wait for a later one.
            try? await Task.sleep(for: .seconds(6))
            app.showPeopleChat = false
        }
    }

    var body: some View {
        CardForm {
            if ownerThings, let store = app.currentStore {
                // A member's new device waiting for the owner's OK; nothing shows when none ask.
                AccessRequestsSection(store: store, name: { names?.person($0)?.name })
                YouGlance(store: store, stores: ownedStores, openPeople: openPeople, openUsage: { showUsage = true },
                          openAsk: openAsk, openFeed: { dismissModal() })
            }

            if ownerThings {
                CardSection {
                    row("Usage", "chart.bar") { showUsage = true }
                    row("Routines", "clock") { showRoutines = true }
                }
            }

            CardSection {
                row(account.displayName ?? account.email ?? "Account", "person.crop.circle", detail: account.isSignedIn ? nil : "Local pairing",
                    subtitle: inviteeOnly ? ownerName.map { InviteeCrew.kithLine(owner: $0) } : nil) { showAccount = true }
                if inviteeOnly, let owner = ownerName {
                    row("Claude account", "sparkles", detail: InviteeCrew.possessive(owner)) { showClaudeAccount = true }
                }
                row("Computers", "desktopcomputer", detail: ComputerProblem.healthLine(in: accounts, hidden: hiddenComputers)) { showComputers = true }
                if ownerThings, let store = app.currentStore {
                    if !store.botGuests.unsupported {
                        row("Your bots", "bubble.left.and.bubble.right") { showBots = true }
                    }
                    row("Keys and accounts", "key") { showKeys = true }
                        .accessibilityHint("Service keys on \(store.hostName)")
                    row("Extensions", "puzzlepiece.extension") {
                        let id = store.computer.id
                        dismissModal()
                        Task {
                            try? await Task.sleep(for: .milliseconds(450))
                            app.marketplace = id
                        }
                    }
                }
            }

            CardSection {
                row("Notifications and display", "bell") { showNotifications = true }
                if ownerThings, app.currentStore != nil {
                    row("Voice and calls", "waveform") { showVoice = true }
                    row("Widgets", "rectangle.stack") { showWidgets = true }
                }
                row("Settings", "gearshape") { showSettings = true }
            }
        }
        .page("You")
        .task(id: app.currentStore?.computer.id) {
            guard ownerThings, let store = app.currentStore else { return }
            let people = PeopleStore(store: store)
            names = people
            await people.load()
        }
        .navigationDestination(isPresented: $showAccount) { AccountSwitcherView(pushed: true) }
        #if DEBUG
        .task {
            // `-kithDemoScreens usage` / `routines` open their page over the You page.
            try? await Task.sleep(for: .milliseconds(600))
            switch DemoScreens.name {
            case "usage": showUsage = true
            case "routines": showRoutines = true
            default: break
            }
        }
        #endif
        .navigationDestination(isPresented: $showComputers) { AccountSwitcherView(pushed: true) }
        .navigationDestination(isPresented: $showBots) {
            if let store = app.currentStore { YourBotsPage(store: store).page("Your bots", pushed: true) }
        }
        .navigationDestination(isPresented: $showUsage) {
            YouComputerPage("Usage") { UsageView().environment($0).id($0.computer.id) }
        }
        .navigationDestination(isPresented: $showRoutines) {
            YouComputerPage("Routines") { RoutinesByAgentView(store: $0).environment($0).id($0.computer.id) }
        }
        .navigationDestination(isPresented: $showVoice) {
            if let store = app.currentStore { VoiceChatSettingsView(pushed: true).environment(store) }
        }
        .navigationDestination(isPresented: $showWidgets) { WidgetsAndActivitiesView() }
        .navigationDestination(isPresented: $showNotifications) { NotificationsSettingsView() }
        .navigationDestination(isPresented: $showSettings) { SettingsView(pushed: true) }
        .kithSheet(isPresented: $showClaudeAccount) { ClaudeAccountSheet(owner: ownerName ?? "The owner") }
        .kithSheet(isPresented: $showKeys) {
            if let store = app.currentStore { KeysAndAccountsView(keys: KeysStore(store: store), hostName: store.hostName) }
        }
    }

    private func row(_ title: String, _ icon: String, detail: String? = nil, subtitle: String? = nil, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            LinkRow {
                HStack(spacing: 8) {
                    // A fixed icon column: SF Symbols differ in width, so the titles would not line up.
                    Image(systemName: icon).frame(width: 24)
                    if let subtitle {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(title)
                            Text(subtitle).font(.subheadline).foregroundStyle(Palette.secondary)
                        }
                    } else {
                        Text(title)
                    }
                    if let detail {
                        Spacer(minLength: 8)
                        Text(detail).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
                    }
                }
            }
        }
        .buttonStyle(.plain)
    }
}

/// A pushed page that shows one computer's data: the last active one, or the one picked here (which also becomes the
/// computer the Usage widget shows). With several computers a badge in the header switches; the figures are always one
/// computer's, never summed.
private struct YouComputerPage<Content: View>: View {
    let title: String
    @ViewBuilder let content: (BotStore) -> Content
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @State private var picked: ComputerID?

    init(_ title: String, @ViewBuilder content: @escaping (BotStore) -> Content) {
        self.title = title
        self.content = content
    }

    var body: some View {
        let store = picked.flatMap(accounts.store(for:)) ?? app.currentStore
        VStack(spacing: 0) {
            PageHeader(title, pushed: true) {
                if let store, accounts.ownedComputers.count > 1 {
                    DropdownMenu {
                        accounts.ownedComputers.map { computer in
                            MenuItem(computer.name, selected: computer.id == store.computer.id) {
                                picked = computer.id
                                accounts.storage.lastComputerId = computer.id
                                WidgetCenter.shared.reloadTimelines(ofKind: "KithUsage")
                            }
                        }
                    } label: {
                        ComputerBadge(store.computer, size: 28)
                    }
                    .accessibilityLabel("Computer: \(store.computer.name)")
                }
            }
            if let store {
                content(store)
            } else {
                EmptyState(title: "No computer yet", systemImage: "desktopcomputer",
                           message: "This shows up once a computer is connected.")
            }
        }
        .background(Palette.background)
        .hidesSystemNavigationBar()
    }
}


/// The top of You: People, this month's spend and what waits on the owner, as three equal glance cards (the
/// Extensions page style, docs/design/DESIGN.md "Page style"). The owner's things only: a guest sees no cards.
/// People and spend are the current computer's, never summed; the asks come from every owned computer because the
/// Feed's "Your turn" does the same.
private struct YouGlance: View {
    let store: BotStore
    let stores: [BotStore]
    let openPeople: () -> Void
    let openUsage: () -> Void
    let openAsk: (BotStore, Entry) -> Void
    /// Join requests are approved on the Feed's Your turn cards, so with only requests waiting the card closes You onto it.
    let openFeed: () -> Void

    @State private var people: PeopleStore
    @State private var spend: Double?
    @State private var spendFailed = false

    init(store: BotStore, stores: [BotStore], openPeople: @escaping () -> Void, openUsage: @escaping () -> Void,
         openAsk: @escaping (BotStore, Entry) -> Void, openFeed: @escaping () -> Void) {
        self.store = store
        self.stores = stores
        self.openPeople = openPeople
        self.openUsage = openUsage
        self.openAsk = openAsk
        self.openFeed = openFeed
        #if DEBUG
        _people = State(initialValue: DemoScreens.active ? PeopleStore.demo() : PeopleStore(store: store))
        #else
        _people = State(initialValue: PeopleStore(store: store))
        #endif
    }

    private var asks: [(store: BotStore, entry: Entry)] {
        #if DEBUG
        if DemoScreens.active { return [] }
        #endif
        return stores.flatMap { s in s.feed.openAsks.map { (s, $0) } }
    }

    private var askCount: Int {
        #if DEBUG
        if DemoScreens.active { return 2 }
        #endif
        return asks.count + stores.reduce(0) { $0 + $1.botGuests.requests.count }
    }

    var body: some View {
        GlanceCards {
            GlanceCard(title: "People", status: peopleStatus, action: openPeople) { faces }
            GlanceCard(title: "Usage", status: "This month", action: openUsage) { big(spendText) }
            GlanceCard(title: "Asks", status: askCount == 0 ? "Nothing waiting" : "Your turn", action: {
                if let first = asks.first { openAsk(first.store, first.entry) } else if askCount > 0 { openFeed() }
            }) { big(String(askCount)) }
        }
        .task(id: store.computer.id) { await load() }
    }

    private func big(_ text: String) -> some View {
        Text(text).font(.title.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1).minimumScaleFactor(0.6).frame(height: 40)
    }

    private var spendText: String {
        #if DEBUG
        if DemoScreens.active { return Spend.money(42) }
        #endif
        return spend.map { Spend.money($0) } ?? (spendFailed ? "–" : "…")
    }

    private var peopleStatus: String {
        guard people.loaded else { return people.unsupported ? "Unavailable" : "…" }
        let n = people.people.count
        return n == 0 ? "Only you" : n == 1 ? "1 person" : "\(n) people"
    }

    @ViewBuilder private var faces: some View {
        if people.loaded, !people.people.isEmpty {
            HStack(spacing: -8) {
                ForEach(people.people.prefix(3)) { person in
                    PersonFace(name: person.name, id: person.personId, size: 32)
                        .padding(2)
                        .background(Circle().fill(Palette.background))
                }
            }
            .frame(height: 40)
        } else if !people.loaded && !people.unsupported {
            big("…")
        } else {
            Image(systemName: "person").font(.title2).foregroundStyle(Palette.text).frame(height: 40)
        }
    }

    private func load() async {
        spend = nil
        spendFailed = false
        async let asking: Void = loadAsks()
        await people.load()
        #if DEBUG
        if DemoScreens.active { await asking; return }
        #endif
        do {
            guard let client = store.client else { spendFailed = true; return }
            spend = try await client.usageReport(.month).total
        } catch {
            spendFailed = true
        }
        await asking
    }

    private func loadAsks() async {
        for s in stores { await s.feed.loadAsks() }
    }
}

/// An invited person's Claude account is the owner's: read-only, and each agent has a monthly limit the owner set.
struct ClaudeAccountSheet: View {
    let owner: String

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Claude account: \(InviteeCrew.possessive(owner))").font(.title3.weight(.semibold)).foregroundStyle(Palette.ink)
            Text("\(owner) pays for the agents \(owner) shared with you. Each agent has a monthly limit set by \(owner).")
                .font(.body).foregroundStyle(Palette.secondary)
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(KithSpacing.gutter)
        .presentationDetents([.medium])
    }
}
