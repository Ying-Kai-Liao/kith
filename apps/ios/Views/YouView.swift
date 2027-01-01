import AuthenticationServices
import KithKit
import KithUI
import Observation
import SwiftUI
import WidgetKit

/// You: what the profile picture opens (design board "You and Extensions", 3 Dec). No title and no row named after
/// you: your picture on top, then two glance cards, then titled sections of 46 pt rows that each say their state.
/// A person invited to a computer who owns none sees only what is theirs: the agents shared with them, this phone and Kith.
struct YouView: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(AccountSession.self) private var account
    @Environment(\.dismissModal) private var dismissModal
    @AppStorage("hiddenComputers") private var hiddenComputers = ""
    @State private var route: YouRoute?
    /// A line over You, set by a page that closed itself (Leave): it must outlive that page.
    @State private var toast: String?
    /// The computer's people, for the names on a device waiting to connect.
    @State private var names: PeopleStore?
    /// What a debug hook or screenshot opens the page on.
    private let opening: YouOpening?
    @State private var widgetsOnScreen: Int?
    @State private var changingPhoto = false
    @State private var naming = false
    @State private var deviceCount = 0
    @State private var computerCounts = ComputerCounts()
    /// The Keys store and the computer it was built for (another owned computer gets its own store). A reference the
    /// pushed Keys page watches itself, so it fills in when `load()` makes the store after the page was pushed.
    @State private var keysHolder = YouKeysHolder()
    private var keys: KeysStore? {
        get { keysHolder.keys }
        nonmutating set { keysHolder.keys = newValue }
    }
    private var keysComputer: ComputerID? {
        get { keysHolder.computer }
        nonmutating set { keysHolder.computer = newValue }
    }
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?
    /// The call engine the Voice settings keep on this phone (`VoiceSettings.engineKey`, which is not visible here).
    @AppStorage("callEngine") private var voiceEngine = "device"

    init(opening: YouOpening? = nil) {
        self.opening = opening
        _route = State(initialValue: opening == .widgets ? .widgets : opening == .extensions ? .extensions : opening == .keys ? .keys : opening == .bots ? .bots : nil)
    }

    /// A guest (joined computers by invite only) has no usage, extensions or widgets: those are the owner's.
    private var ownerThings: Bool { accounts.computers.isEmpty || !accounts.ownedComputers.isEmpty }

    /// Someone invited to a computer who owns none.
    private var inviteeOnly: Bool { !accounts.computers.isEmpty && accounts.ownedComputers.isEmpty }

    /// The computer the owner-only parts read: one this account owns, never `app.currentStore` (a member computer for an
    /// invitee who also owns a Mac, where usage and keys are owner-only).
    private var ownedStore: BotStore? { youOwnedStore(app: app, accounts: accounts) }

    /// Kept per computer outside this page (rebuilt on every open), so coming back shows the last numbers at once and
    /// another computer's numbers never show under this one.
    private var glance: YouSummary { YouSummary.cached(for: inviteeOnly ? "shared" : ownedStore?.computer.id ?? "none") }

    /// The stores of the computers other people shared agents on.
    private var memberStores: [BotStore] {
        accounts.computers.filter { accounts.role(for: $0.id) == .member }.compactMap { accounts.store(for: $0.id) }
    }

    /// What the page loads for: the owned computer, or for an invitee each sharer's computer and whether it is online, so
    /// the load runs again when a Mac that was offline comes back.
    private var loadKey: String {
        if let owned = ownedStore { return owned.computer.id }
        return memberStores.map { "\($0.computer.id):\($0.connection == .online)" }.joined(separator: ",")
    }

    /// The computers other people shared agents on, one sharer each.
    private var sharers: [YouSharer] {
        let members = memberStores
        let inviter = members.count == 1 && chats?.ready == true
            ? chats?.contacts.first { $0.role == .invitee }.flatMap(PersonChatNames.known) : nil
        return members.map { store in
            let names = store.roster.filter { !$0.isGroup }.map(\.name)
            // Never the computer's name: "Studio Mac's keys and browsers" is not a person.
            let owner = InviteeCrew.ownerName(roomOwner: store.myRooms.values.compactMap(\.ownerName).first, inviter: inviter) ?? "The sharer"
            return YouSharer(computerId: store.computer.id, owner: owner, host: store.hostName, agents: names)
        }
    }

    var body: some View {
        PageScroll {
            header
            if ownerThings, let store = ownedStore {
                // A member's new device waiting for the owner's OK; nothing shows when none ask.
                AccessRequestsSection(store: store, name: { names?.person($0)?.name })
                YouGlance(summary: glance, chats: chats, openPeople: openPeople, openUsage: { route = .usage })
            } else if inviteeOnly {
                YouInviteeGlance(sharers: sharers, agents: sharedAgents, summary: glance, openUsage: { if let first = sharers.first { route = .sharer(first) } })
            }

            if ownerThings {
                PageSection("Your agents") {
                    PageGrid {
                        PageRow(title: "Routines", subtitle: glance.routinesLine, trailing: .chevron, open: { route = .routines }) { TileIcon(systemName: "clock") }
                        if let store = ownedStore {
                            PageRow(title: "Extensions", subtitle: extensionsLine(store), trailing: .chevron, open: { route = .extensions }) {
                                TileIcon(systemName: "puzzlepiece.extension")
                            }
                            PageRow(title: "Keys and accounts", subtitle: keysLine.text, shorter: keysLine.shorter, trailing: .chevron, warning: keysLine.warning, open: { route = .keys }) {
                                TileIcon(systemName: "key")
                            }
                            .accessibilityHint("Service keys on \(store.hostName)")
                        }
                        extraRows
                    }
                }
            }

            if inviteeOnly {
                PageSection("Shared with you") {
                    PageGrid {
                        ForEach(sharers) { sharer in
                            PageRow(title: sharer.owner, subtitle: sharer.sharesLine, shorter: sharer.shorterLines, trailing: .chevron, open: { route = .sharer(sharer) }) {
                                PersonFace(name: sharer.owner, id: "owner", size: 46)
                            }
                        }
                        extraRows
                    }
                }
            }

            if ownerThings {
                YourDevicesSection(signedIn: account.isSignedIn, counts: $computerCounts, title: "Computers", showsPhones: false)
            }

            PageSection("This phone") {
                PageGrid {
                    PageRow(title: "Notifications", subtitle: "Asks and calls", trailing: .chevron, open: { route = .notifications }) { TileIcon(systemName: "bell") }
                    if ownerThings, ownedStore != nil {
                        PageRow(title: "Voice and calls", subtitle: voiceLine, trailing: .chevron, open: { route = .voice }) { TileIcon(systemName: "waveform") }
                        PageRow(title: "Widgets", subtitle: widgetsLine, trailing: .chevron, open: { route = .widgets }) { TileIcon(systemName: "rectangle.stack") }
                    }
                    PageRow(title: "Display", subtitle: displayLine, trailing: .chevron, open: { route = .display }) {
                        TileIcon(systemName: "circle.lefthalf.filled")
                    }
                }
            }

            PageSection("Kith") {
                PageGrid {
                    let hidden = HiddenAgentsPage.hiddenCount(in: accounts)
                    if hidden > 0 {
                        PageRow(title: "Hidden agents", subtitle: "\(hidden) hidden from Crew", trailing: .chevron, open: { route = .hidden }) { TileIcon(systemName: "eye.slash") }
                    }
                    PageRow(title: "Privacy", subtitle: "", trailing: .chevron, open: { route = .privacy }) { TileIcon(systemName: "shield") }
                    PageRow(title: "About", subtitle: "Kith \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")", trailing: .chevron, open: { route = .about }) {
                        TileIcon(systemName: "info.circle")
                    }
                }
            }

            // One group, so the name sits with the account rows.
            if yourName != nil || SwitchAccountSection.offered(account) {
                VStack(alignment: .leading, spacing: 4) {
                    if let yourName {
                        PageGrid { YourNameRow(yourName) { naming = true } }
                    }
                    SwitchAccountSection()
                }
            }

            if account.isSignedIn || demoSignedIn {
                VStack(spacing: 8) {
                    PageEndButton("Sign out", role: .destructive,
                                  confirm: (title: "Sign out of this account?", message: "This iPhone forgets its Macs. Your agents stay on them.", action: "Sign out"), asking: demoSignOut) { // pronoun-ok: about a phone and Macs, things
                        Task { await app.signOut() }
                    }
                    if offersDelete {
                        Button {
                            Task { await app.askToDeleteAccount() }
                        } label: {
                            Text("Delete account").font(.subheadline.weight(.medium)).foregroundStyle(Palette.danger)
                                .frame(maxWidth: .infinity, minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
                .disabled(account.isBusy)
            }
        }
        // A bar of its own, so scrolled rows end under it instead of drawing beneath the share and close buttons.
        .safeAreaInset(edge: .top, spacing: 0) {
            HStack(alignment: .top) {
                // The share entry point the people-share work fills; it takes no room until it has something to show.
                AccountShareSlot()
                Spacer(minLength: 0)
                IconButton("Close", systemImage: "xmark") { dismissModal() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(8)
            .background(Palette.background)
        }
        .hidesSystemNavigationBar()
        .task(id: loadKey) { await load() }
        .task(id: account.isSignedIn) { await loadDevices() }
        .task(id: account.userID) {
            guard let cloud = app.cloud else { return }
            await app.deletion.check(cloud: cloud.baseURL.absoluteString) { try await cloud.deletePreview() }
        }
        .kithOverlay(isPresented: Binding(
            get: { app.deletion.phase != nil && app.deletion.userID == account.userID },
            // After the account is gone the root shows the result, so tearing this page down must not clear it.
            set: { if !$0, app.deletion.userID == account.userID { app.deletion.close() } }
        )) { close in
            DeleteAccountLayer(close: close)
        }
        .task(id: ownedStore?.computer.id) {
            guard ownerThings, let store = ownedStore else { return }
            let people = PeopleStore(store: store)
            names = people
            await people.load()
        }
        .task { await loadWidgets() }
        .defaultScrollAnchor(scrolledShot ? .bottom : .top)
        .navigationDestination(item: $route) { route in destination(route) }
        .ownToast($toast)
        .sheet(isPresented: $changingPhoto) { ProfileImagePicker() }
        .sheet(isPresented: $naming) { nameSheet }
        // Another device may have named the account since this one read it.
        // And again as the sheet opens.
        .task(id: "\(account.userID ?? "")|\(naming)") { await account.refreshUser() }
        .onChange(of: account.userID) { naming = false }
        #if DEBUG
        .task {
            // `-kithDemoScreens usage` / `routines` open their page over the You page.
            try? await Task.sleep(for: .milliseconds(600))
            switch DemoScreens.name {
            case "usage": route = .usage
            case "routines": route = .routines
            case "you-name-edit", "you-name-failed": naming = true
            case "invitee-you-sharer", "invitee-accounts-you", "invitee-accounts-you-connecting", "invitee-accounts-you-signedout", "invitee-accounts-you-off", "invitee-leave-confirm", "invitee-leave-leaving", "invitee-leave-failed", "invitee-leave-partial":
                route = sharers.first.map(YouRoute.sharer)
            case "invitee-leave-toast":
                // The state after a leave: the computer is forgotten, so Kai's share is gone from You.
                let owner = sharers.first?.owner ?? "Kai"
                for sharer in sharers { accounts.forget(sharer.computerId) }
                toast = MemberLeaveWords.toast(owner: owner)
            default: break
            }
        }
        #endif
    }

    @AppStorage(AppearancePreference.key) private var appearance = AppearancePreference.system.rawValue

    // MARK: header

    /// Your picture centred on top with your name and how you signed in, as on Apple's account page. The picture is a
    /// header: tapping it changes the picture, nothing else.
    private var header: some View {
        VStack(spacing: 0) {
            Button { changingPhoto = true } label: { YouPicture(editable: account.isSignedIn || demoNameShot) }
                .buttonStyle(PressScale())
                .disabled(!account.isSignedIn)
                .accessibilityLabel("Change photo")
            if let yourName, yourName.name == nil {
                AddYourNamePill { naming = true }.padding(.top, 12)
            } else {
                Text(yourName?.name ?? account.email ?? "You")
                    .font(.title2.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1).truncationMode(.middle).padding(.top, 12)
            }
            Button { route = .account } label: {
                Text(signedInLine).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
            }
            .buttonStyle(.plain)
            .padding(.top, 3)
            .accessibilityHint("Computers")
            if !account.isSignedIn && !demoNameShot {
                // The same buttons as the Account page.
                if account.isConfigured { SignInButtons().padding(.top, 16) }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.top, 28)
    }

    /// "Signed in with Apple · 3 devices"; one device says no count.
    private var signedInLine: String {
        guard account.isSignedIn || demoNameShot else {
            // A build without accounts can't sign in, so the line counts the Macs instead.
            guard !account.isConfigured else { return "Not signed in" }
            let macs = computerCounts.macs
            return macs == 0 ? "No Macs yet" : "\(macs) \(macs == 1 ? "Mac" : "Macs")"
        }
        var line = account.signInProvider.map { "Signed in with \($0)" } ?? "Signed in"
        #if DEBUG
        if DemoScreens.active { line = "Signed in with Apple" }
        #endif
        if deviceCount > 1 { line += " · \(deviceCount) devices" }
        return line
    }

    // MARK: your name

    /// The row's state; nil signed out. The demos have no account, so theirs show a made-up name, or none.
    private var yourName: YourName? {
        #if DEBUG
        if DemoScreens.active {
            return YourName(signedIn: true, own: DemoScreens.name?.contains("you-noname") == true ? nil : "Ines Duarte")
        }
        #endif
        return YourName(signedIn: account.isSignedIn, own: account.ownName)
    }

    /// The name shots draw the top of the page as a signed-in person sees it.
    private var demoNameShot: Bool {
        #if DEBUG
        DemoScreens.name?.contains("you-name") == true || DemoScreens.name?.contains("you-noname") == true
        #else
        false
        #endif
    }

    private var nameSheet: some View {
        var draft: String?
        var failed = false
        #if DEBUG
        if DemoScreens.name == "you-name-edit" || DemoScreens.name == "you-name-failed" {
            draft = "In\u{EA}s Duarte"
            failed = DemoScreens.name == "you-name-failed"
        }
        #endif
        return YourNameSheet(current: yourName?.name, draft: draft, failed: failed, save: saveName, close: { naming = false })
    }

    /// The name step's save (`NamePrompt`): that question is then answered on this device too.
    private func saveName(_ name: String) async -> Bool {
        let id = account.userID
        guard await account.setName(name) else { return false }
        if let id { SharedStore.Context(accountID: id).nameAskSkipped = true }
        // Any signed-in call makes the cloud read the new name soon.
        Task { _ = try? await app.cloud?.computers() }
        return true
    }

    // MARK: rows

    /// The engine that carries calls, as the Voice settings pick it.
    private var voiceLine: String {
        switch voiceEngine {
        case "kith": "Kith voice"
        case "openai": "OpenAI Realtime"
        case "gemini": "Gemini Live"
        default: "On this iPhone"
        }
    }

    /// Kith widgets on the Home Screen, when the system says; else the short fixed line.
    private var widgetsLine: String {
        guard let count = widgetsOnScreen else { return "Home Screen and Live Activities" }
        return count == 0 ? "None on your Home Screen" : "\(count) on your Home Screen"
    }

    private var displayLine: String {
        let preference = AppearancePreference(stored: appearance)
        return preference == .system ? "Match the system" : preference.label
    }

    /// Telegram and Discord, and the bots an invited person invited: pages that held a Settings section before.
    @ViewBuilder private var extraRows: some View {
        if !botStores.isEmpty {
            PageRow(title: "Your bots", subtitle: "", trailing: .chevron, open: { route = .bots }) { TileIcon(systemName: "bubbles.and.sparkles") }
        }
        if linkStore != nil {
            PageRow(title: "Telegram and Discord", subtitle: "Link your account", trailing: .chevron, open: { route = .link }) {
                TileIcon(systemName: "paperplane")
            }
        }
    }

    /// Where Telegram and Discord are linked: an owner's online computer, else for an invited person a computer shared
    /// with them. An owner never links through someone else's computer.
    private var linkStore: BotStore? {
        if let owned = ownedStore {
            if owned.connection == .online { return owned }
            return accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }.first { $0.connection == .online }
        }
        guard inviteeOnly else { return nil }
        return memberStores.first { $0.connection == .online }
    }

    /// The computers whose bots show in Your bots: the owner's and the ones other people shared agents on.
    private var botStores: [BotStore] {
        accounts.computers.compactMap { accounts.store(for: $0.id) }
            .filter { $0.connection == .online && !$0.botGuests.unsupported && $0.botGuests.loaded }
    }

    /// The agents other people shared with an invited person, for the glance card's faces.
    private var sharedAgents: [Bot] { memberStores.flatMap { $0.roster.filter { !$0.isGroup } } }

    /// The People card: Crew, on its People chip.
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

    private func extensionsLine(_ store: BotStore) -> String {
        let connectors = store.installedConnectors.count, skills = store.installedSkills.count
        var parts: [String] = []
        if connectors > 0 { parts.append(connectors == 1 ? "1 connector" : "\(connectors) connectors") }
        if skills > 0 { parts.append(skills == 1 ? "1 skill" : "\(skills) skills") }
        return parts.isEmpty ? "Connectors and skills" : parts.joined(separator: " · ")
    }

    private var keysLine: (text: String, shorter: [String], warning: Bool) {
        guard let keys, keys.loaded else { return ("Service keys and logins", [], false) }
        let services = keys.groups.count
        var text = services == 0 ? "No services yet" : services == 1 ? "1 service" : "\(services) services"
        let signedOut = keys.connectorRows.filter(\.needsSignIn).map(\.name)
        if let first = signedOut.first {
            text += " · " + (signedOut.count == 1 ? "\(first) signed out" : "\(signedOut.count) signed out")
            return (text, signedOut.count == 1 ? ["\(signedOut.count) signed out"] : [], true)
        }
        return (text, [], false)
    }

    // MARK: pages

    @ViewBuilder private func destination(_ route: YouRoute) -> some View {
        switch route {
        case .account: AccountSwitcherView(pushed: true)
        case .usage: YouUsagePage()
        case .extensions: YouExtensionsPage()
        case .keys: YouKeysPage(holder: keysHolder)
        case .routines: YouRoutinesPage()
        case .bots:
            // The owner invites and manages bots here; a person invited elsewhere sees the bots they invited.
            if ownerThings, let store = ownedStore {
                BotsView(stores: [store], root: false, viewer: .owner)
            } else {
                BotsView(stores: botStores, root: false, viewer: .invitee)
            }
        case .voice: if let store = ownedStore { VoiceChatSettingsView(pushed: true).environment(store) }
        case .widgets: WidgetsAndActivitiesView()
        case .notifications: NotificationsSettingsView()
        case .display: DisplayPage()
        case .privacy: PrivacyPage()
        case .hidden: HiddenAgentsPage()
        case .about: AboutPage()
        case .link:
            if let store = linkStore { YouSectionPage("Telegram and Discord") { LinkChatSection(store: store) } }
        case .sharer(let sharer): YouSharerPage(sharer: sharer, left: { toast = $0 })
        }
    }

    // MARK: data

    private func load() async {
        #if DEBUG
        if DemoScreens.active {
            deviceCount = 3
            if let store = ownedStore { prepareKeys(for: store) }
            await glance.demo()
            await keys?.load()
            return
        }
        #endif
        if inviteeOnly {
            await glance.loadShared(stores: memberStores)
            return
        }
        guard let store = ownedStore else { return }
        let keys = prepareKeys(for: store)
        async let loadedKeys: Void = keys.load()
        await glance.loadOwned(store: store)
        await loadedKeys
    }

    /// The Keys store for this computer, kept across renders and rebuilt only when another computer is picked.
    @discardableResult
    private func prepareKeys(for store: BotStore) -> KeysStore {
        if keysComputer == store.computer.id, let keys { return keys }
        let made = KeysStore(store: store)
        keys = made
        keysComputer = store.computer.id
        keysHolder.hostName = store.hostName
        return made
    }

    private func loadWidgets() async {
        #if DEBUG
        if DemoScreens.active { widgetsOnScreen = 2; return }
        #endif
        let kinds: [String]? = await withCheckedContinuation { continuation in
            WidgetCenter.shared.getCurrentConfigurations { continuation.resume(returning: (try? $0.get())?.map(\.kind)) }
        }
        widgetsOnScreen = kinds?.filter { $0.hasPrefix("Kith") }.count
    }

    /// The `you-scrolled` screenshot starts at the foot of the page.
    private var scrolledShot: Bool {
        #if DEBUG
        ["you-scrolled", "you-switch", "you-switch-add", "you-signout", "you-name", "you-noname", "you-name-edit", "you-name-failed"].contains(DemoScreens.name ?? "")
        #else
        false
        #endif
    }

    /// Only a cloud that answered it can delete accounts gets the row.
    private var offersDelete: Bool {
        guard let cloud = app.cloud else { return false }
        return app.deletion.offering.contains(cloud.baseURL.absoluteString)
    }

    /// The demo has no account, so its screenshots show the Sign out button anyway.
    private var demoSignedIn: Bool {
        #if DEBUG
        DemoScreens.active
        #else
        false
        #endif
    }

    /// The `you-signout` screenshot opens the confirmation.
    private var demoSignOut: Bool {
        #if DEBUG
        DemoScreens.name == "you-signout"
        #else
        false
        #endif
    }

    private func loadDevices() async {
        guard account.isSignedIn, let cloud = app.cloud else { return }
        if let list = try? await cloud.devices() { deviceCount = list.filter { $0.revoked != true }.count }
    }
}

/// The delete card over You, with Apple's own sheet for an account that signs in with Apple.
private struct DeleteAccountLayer: View {
    let close: () -> Void
    @Environment(AppStore.self) private var app
    @Environment(AccountSession.self) private var account
    @Environment(\.authorizationController) private var authorization

    var body: some View {
        if let phase = app.deletion.phase {
            DeleteAccountCard(phase: phase, delete: { Task { await app.deletion.delete(apple: appleProof) } }, close: close)
        }
    }

    /// A fresh code from Apple, which the cloud uses to end Sign in with Apple. A phone that can't ask goes on without
    /// one, and the result then says how to remove Kith in Settings.
    private func appleProof() async -> AppleProof {
        guard account.signsInWithApple else { return .none }
        do {
            let result = try await authorization.performRequest(ASAuthorizationAppleIDProvider().createRequest())
            guard case .appleID(let credential) = result,
                  let code = credential.authorizationCode.flatMap({ String(data: $0, encoding: .utf8) }) else { return .none }
            return .code(code)
        } catch let error as ASAuthorizationError where error.code == .canceled {
            return .cancelled
        } catch {
            return .none
        }
    }
}

/// What You opens on when a hook or screenshot asks for it.
/// What You keeps for the Keys page: the store `load()` made and the computer it is for.
@MainActor @Observable final class YouKeysHolder {
    var keys: KeysStore?
    var computer: ComputerID?
    var hostName = ""
}

/// Keys and accounts pushed from You. Before the store exists it shows the page's own shapes, never an empty page.
private struct YouKeysPage: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    let holder: YouKeysHolder

    var body: some View {
        // Like Extensions, the page finds the owned computer itself: You's own `load()` may not have made the store (or
        // may have made it for another computer) by the time this page is on screen.
        let store = youOwnedStore(app: app, accounts: accounts)
        Group {
            if let keys = holder.keys, store == nil || holder.computer == store?.computer.id {
                KeysAndAccountsView(keys: keys, hostName: holder.hostName, root: false, back: "You")
            } else {
                InnerPage("Keys and accounts", back: "You") {
                    TileIcon(systemName: "key", size: 36)
                } context: {
                    EmptyView()
                } content: {
                    PageSection("Services") { PageSkeleton(rows: 4) }
                }
            }
        }
        .task(id: store?.computer.id) {
            guard let store, holder.keys == nil || holder.computer != store.computer.id else { return }
            let made = KeysStore(store: store)
            holder.keys = made
            holder.computer = store.computer.id
            holder.hostName = store.hostName
            await made.load()
        }
    }
}

enum YouOpening { case widgets, keys, bots, extensions }

/// Where a pushed page of You goes.
enum YouRoute: Hashable, Identifiable {
    case account, usage, routines, voice, widgets, notifications, display, privacy, hidden, about, link, extensions, keys, bots
    case sharer(YouSharer)

    var id: Self { self }
}

/// The computer one other person shared agents on, as You shows it: one row each.
struct YouSharer: Hashable, Identifiable {
    let computerId: ComputerID
    let owner: String
    let host: String
    let agents: [String]
    var id: ComputerID { computerId }

    /// What to show when the full line does not fit.
    var shorterLines: [String] { agents.count > 1 ? ["Shares \(agents.count) agents"] : [] }

    /// "Shares designer and coder", then "designer, coder and 1 more".
    var sharesLine: String {
        switch agents.count {
        case 0: return "Hasn't shared an agent yet"
        case 1: return "Shares \(agents[0])"
        case 2: return "Shares \(agents[0]) and \(agents[1])"
        default: return "Shares \(agents[0]), \(agents[1]) and \(agents.count - 2) more"
        }
    }
}

/// The computer the owner-only parts of You read: the current one when this account owns it, else the first it owns.
@MainActor func youOwnedStore(app: AppStore, accounts: AccountStore) -> BotStore? {
    if let current = app.currentStore, accounts.role(for: current.computer.id) == .owner { return current }
    return accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }.first
}

/// The 88 pt picture on top: your photo or Kith sky, with the Edit band at its foot while it can be changed.
private struct YouPicture: View {
    let editable: Bool
    @Environment(AccountSession.self) private var account

    var body: some View {
        ZStack(alignment: .bottom) {
            if let url = account.avatarURL {
                AccountAvatar(url: url, email: account.email, size: 88)
            } else {
                SkyPatch(id: account.userID ?? "you", size: 88, isYou: true)
            }
            if editable {
                Text("EDIT").font(.system(size: 10.5, weight: .semibold)).tracking(0.6).foregroundStyle(.white)
                    .frame(maxWidth: .infinity, minHeight: 22).background(.black.opacity(0.3))
            }
        }
        .frame(width: 88, height: 88)
        .clipShape(Circle())
        .overlay(Circle().strokeBorder(.white.opacity(0.85), lineWidth: 1.5))
    }
}

/// The top of an owner's You: who they share with and this month's spend, two glance cards. People and spend are the
/// owner's computer's, never summed across computers.
private struct YouGlance: View {
    let summary: YouSummary
    let chats: PersonChatStore?
    let openPeople: () -> Void
    let openUsage: () -> Void

    var body: some View {
        GlanceCards {
            GlanceCard(title: peopleTitle, status: peopleStatus, action: openPeople) { faces }
            GlanceCard(title: "Usage", status: "this month", action: openUsage) { big(spendText) }
        }
    }

    private func big(_ text: String) -> some View {
        Text(text).font(.title.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1).minimumScaleFactor(0.6).frame(height: 40)
    }

    private var spendText: String {
        summary.spend.map { Spend.money($0) } ?? (summary.spendFailed ? "–" : "…")
    }

    private var people: [HostPerson] { summary.people?.people ?? [] }

    /// Newest chat first; people nobody has written to keep the host's order after them.
    private var recent: [HostPerson] {
        guard let chats, chats.ready else { return people }
        func at(_ person: HostPerson) -> Int64 {
            PersonChatMatch.contact(for: person, in: chats.contacts).flatMap { chats.row(for: $0, person: person)?.at } ?? 0
        }
        return people.enumerated().sorted { (at($0.element), -$0.offset) > (at($1.element), -$1.offset) }.map(\.element)
    }

    private var peopleTitle: String {
        guard let store = summary.people, store.loaded else { return summary.people?.unsupported == true ? "People" : "…" }
        return people.isEmpty ? "Only you" : people.count == 1 ? "1 person" : "\(people.count) people"
    }

    private var peopleStatus: String {
        guard summary.people?.loaded == true else { return summary.people?.unsupported == true ? "Unavailable" : " " }
        let agents = Set(people.flatMap { $0.agents.keys })
        return people.isEmpty ? "Add people" : "on \(agents.count) agent\(agents.count == 1 ? "" : "s")"
    }

    @ViewBuilder private var faces: some View {
        if !people.isEmpty {
            HStack(spacing: -8) {
                ForEach(recent.prefix(3)) { person in
                    PersonFace(name: person.name, id: person.accountSeed, size: 32, sky: person.sky)
                        .padding(2)
                        .background(Circle().fill(Palette.background))
                }
            }
            .frame(height: 40)
        } else {
            Image(systemName: "person").font(.title2).foregroundStyle(Palette.text).frame(height: 40)
        }
    }
}

/// The glance of someone invited to a computer who owns none: the agents shared with them and what they have used,
/// of the limit when every agent has one. Their own figures only; the owner pays.
private struct YouInviteeGlance: View {
    let sharers: [YouSharer]
    /// The shared agents, whose faces the first card shows.
    let agents: [Bot]
    let summary: YouSummary
    let openUsage: () -> Void

    var body: some View {
        GlanceCards {
            GlanceCard(title: agentsTitle, status: sharedBy, action: {}) {
                HStack(spacing: -8) {
                    ForEach(agents.prefix(3)) { bot in
                        CharacterAvatar(bot: bot, size: 32, animated: false)
                            .padding(2)
                            .background(Circle().fill(Palette.background))
                    }
                }
                .frame(height: 40)
            }
            .disabled(true)
            GlanceCard(title: "Usage", status: usageStatus, action: openUsage) {
                Text(spent).font(.title.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1).minimumScaleFactor(0.6).frame(height: 40)
            }
            .disabled(sharers.isEmpty)
        }
    }

    private var agentCount: Int { sharers.reduce(0) { $0 + $1.agents.count } }
    private var agentsTitle: String { agentCount == 1 ? "1 agent" : "\(agentCount) agents" }
    private var sharedBy: String { sharers.count == 1 ? "shared by \(sharers[0].owner)" : "shared by \(sharers.count) people" }
    private var payer: String { sharers.count == 1 ? "\(sharers[0].owner) pays" : "paid by \(sharers.count) people" }

    private var spent: String {
        guard let rows = summary.shared else { return summary.sharedFailed ? "–" : "…" }
        return Spend.money(Double(rows.reduce(0) { $0 + ($1.spentCents ?? 0) }) / 100)
    }

    /// "of $20 · Kai pays" only when every agent has a limit; otherwise "this month · Kai pays".
    private var usageStatus: String {
        guard let rows = summary.shared, !rows.isEmpty, rows.allSatisfy({ $0.limitCents != nil }) else { return "this month · \(payer)" }
        return "of \(Spend.money(Double(rows.reduce(0) { $0 + ($1.limitCents ?? 0) }) / 100)) · \(payer)"
    }
}

/// A pushed page with its back button and one existing Settings section in it (Telegram and Discord, Your bots).
private struct YouSectionPage<Content: View>: View {
    let title: String
    @ViewBuilder let content: Content

    init(_ title: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        CardForm { content }
            .page(title, pushed: true)
    }
}

/// Extensions draws its own InnerPage header and switches computers in its context line, so this only picks the store.
private struct YouExtensionsPage: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @State private var picked: ComputerID?

    var body: some View {
        if let store = picked.flatMap(accounts.store(for:)) ?? youOwnedStore(app: app, accounts: accounts) {
            let id = store.computer.id
            MarketplaceView(computers: accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }
                                .filter { $0.connection == .online }
                                .map { ($0.computer.id, $0.hostName) },
                            computer: Binding(get: { id }, set: { picked = $0 }),
                            back: "You")
                .environment(store).id(id)
        }
    }
}

/// Usage draws its own InnerPage header, so this picks the computer like YouComputerPage without a second header.
private struct YouUsagePage: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @State private var picked: ComputerID?

    var body: some View {
        if let store = picked.flatMap(accounts.store(for:)) ?? youOwnedStore(app: app, accounts: accounts) {
            UsageView(
                computers: accounts.ownedComputers.count > 1 ? accounts.ownedComputers : [],
                pick: { id in
                    picked = id
                    accounts.storage.lastComputerId = id
                    WidgetCenter.shared.reloadTimelines(ofKind: "KithUsage")
                }
            )
            .environment(store).id(store.computer.id)
        } else {
            YouComputerPage("Usage") { _ in EmptyView() }
        }
    }
}

/// Routines draws its own InnerPage header, so this picks the computer like YouUsagePage without a second header.
private struct YouRoutinesPage: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @State private var picked: ComputerID?

    var body: some View {
        if let store = picked.flatMap(accounts.store(for:)) ?? youOwnedStore(app: app, accounts: accounts) {
            RoutinesByAgentView(
                store: store,
                computers: accounts.ownedComputers.count > 1 ? accounts.ownedComputers : [],
                pick: { id in
                    picked = id
                    accounts.storage.lastComputerId = id
                }
            )
            .environment(store).id(store.computer.id)
        } else {
            YouComputerPage("Routines") { _ in EmptyView() }
        }
    }
}

/// A pushed page that shows one computer's data: the last active one, or the one picked here (which also becomes the
/// computer the Usage widget shows). With several computers a badge in the header switches; the figures are always one
/// computer's, never summed. Only computers this account owns: Usage and Routines are the owner's.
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
        let store = picked.flatMap(accounts.store(for:)) ?? youOwnedStore(app: app, accounts: accounts)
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
