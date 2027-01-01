import KithKit
import KithUI
import SwiftUI
import Observation
import UserNotifications
import WidgetKit

@main
struct KithApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var app = AppStore.shared
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage("onboardingCompleted") private var onboardingCompleted = false
    /// Cold launch with a computer to reach: the splash covers its connect and catch-up.
    @State private var launching = !AppStore.shared.accounts.computers.isEmpty && !DemoScreens.active
    init() {
        // A tapped widget bot arrives as an intent, not a URL.
        OpenBotIntent.open = { AppStore.shared.open($0) }
        KithUIFonts.register()
        PageHostStartup.prewarm()
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .id("\(app.contextID)#\(app.generation)")
                .environment(app)
                .environment(app.accounts)
                .environment(app.account)
                .environment(\.agentShareSheet, AgentShareSheet { store, agent, name in AnyView(ShareAgentSheet(store: store, agent: agent, name: name)) })
                .environment(\.profilePhotoChange, app.account.isSignedIn || DemoScreens.active ? ProfilePhotoChange(
                    photo: { [account = app.account] in account.ownPhotoURL },
                    picker: { [account = app.account] in AnyView(ProfileImagePicker().environment(account)) }) : nil)
                .tint(Palette.accent)
                .appTextSize()
                .appAppearance()
                // No scroll indicators anywhere in the app.
                .scrollIndicators(.never)
                .kithSheet(isPresented: Binding(
                    get: { (onboardingCompleted || app.account.isSignedIn) && app.account.showSwitcher },
                    set: { app.account.showSwitcher = $0 }
                )) {
                    // Holds the pushes inside the sheet (Computers & settings, Widgets); no bar shows.
                    NavigationStack { AccountSwitcherView() }
                        .environment(app)
                        .environment(app.accounts)
                        .environment(app.account)
                        .tint(Palette.accent)
                }
                .kithSheet(item: Binding(get: { app.inviteJoin }, set: { if $0 == nil { app.closeInviteJoin() } })) { join in
                    // Above RootView, which is rebuilt when signing in switches the account's stores.
                    InviteJoinView(model: join)
                        .environment(app)
                        .environment(app.accounts)
                        .environment(app.account)
                        .tint(Palette.accent)
                }
                .modifier(NamePrompt(app: app))
                .kithSheet(item: Binding(get: { app.addPeople }, set: { if $0 == nil { app.closeAddPeople() } })) { model in
                    // Above RootView like the invite join: a link or a scan can open it from anywhere.
                    AccountPhotoEnvironment {
                        AddPeopleSheet(model: model)
                    }
                    .environment(app)
                    .environment(app.accounts)
                    .environment(app.account)
                    .tint(Palette.accent)
                }
                .kithOverlay(isPresented: Binding(get: { app.linkAdd != nil }, set: { if !$0 { app.closeLinkAdd() } })) { close in
                    // A contact link asks first, on its own over whatever screen was up.
                    if let model = app.linkAdd { AddPeopleLinkCard(model: model, close: close) }
                }
                .overlay {
                    // The sheet carries its own copy, above it; this one is for every other screen.
                    if app.addPeople == nil {
                        PeopleAddedBanner(chats: app.personChats) { app.accounts.selection = PersonChatRoute.ref($0) }
                    }
                }
                .notificationsPrePrompt(ready: app.invitePrompt != nil, owner: app.invitePrompt?.owner ?? "", agent: app.invitePrompt?.agent ?? "")
                .onChange(of: app.account.userID, initial: true) { _, userID in
                    app.switchAccount(to: userID)
                }
                .overlay {
                    // Once the account is gone the whole window is rebuilt, so what came of the delete is said above it.
                    if let phase = app.deletion.phase, app.deletion.userID != app.account.userID {
                        DeleteAccountCard(phase: phase, delete: { Task { await app.deletion.delete(apple: { .none }) } },
                                          close: { app.deletion.close() })
                    }
                }
                .overlay {
                    if launching {
                        LaunchSplash(stores: app.accounts.computers.compactMap { app.accounts.store(for: $0.id) }) {
                            withAnimation(.easeOut(duration: 0.35)) { launching = false }
                        }
                    }
                }
                .onOpenURL { url in app.open(url) }
                // Universal links (https://kithbot.app/i/...) may arrive as a web activity rather than through onOpenURL.
                .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { activity in
                    if let url = activity.webpageURL { app.open(url) }
                }
                .onChange(of: onboardingCompleted) { _, done in if done { Analytics.shared.capture(.onboardingCompleted) } }
                .onChange(of: scenePhase, initial: true) { _, phase in
                    switch phase {
                    case .active: Analytics.shared.becameActive()
                    case .background: Analytics.shared.enteredBackground()
                    default: break
                    }
                    // Only leaving for the background disconnects; `.inactive` (Control Center,
                    // app switcher, system prompts) comes and goes too often to drop the link.
                    app.accounts.setActive(phase != .background && !DemoScreens.active)
                    // Back in the app: a computer may have joined the account meanwhile.
                    if phase == .active {
                        Task { await app.accounts.refreshCloud() }
                        app.deliverShares()
                    }
                }
                #if DEBUG
                .modifier(DebugHooks(app: app))
                #endif
        }
    }
}

#if DEBUG
/// The screenshot and simulator hooks (galleries, pairing, demo screens), kept out of `KithApp.body` so its
/// modifier chain stays quick to type-check.
private struct DebugHooks: ViewModifier {
    let app: AppStore
    /// The agent sheet demo shots (`-kithDemoScreens agent`, `agent-memory`, `agent-settings`).
    @State private var agentScreen: String?
    /// The share sheet demo shots (`share-sheet`, `share-link`).
    @State private var shareScreen: String?
    /// The share extension's composer over the app (`share-ext-<opening>-<content>`, see ShareDemo).
    @State private var shareExtScreen: String?
    /// The invitee's invite screen and wait box (`invitee-invite`, `invitee-wait`), a used invite (`invitee-used`,
    /// `-in` signed in, `-other` refused) and a failed sign-in (`invitee-signin-error`).
    @State private var inviteeJoinScreen: String?
    /// The bot guest demo shots (`bots-edit`, `bots-invite`, `bots-result`, `bots-detail`, `bots-remove`).
    @State private var botScreen: String?
    /// The person page demo shots (`person`, `person-paused`).
    @State private var personScreen: String?
    /// The share sheet over Ben's chat (`people-share-sheet`).
    @State private var peopleShareSheet = false
    /// The You page demo shots (`you`, `usage`, `routines`): YouView opens the page itself.
    @State private var youScreen: String?
    /// The group room demo shots over the open room (`room-add`, `room-info`).
    @State private var roomScreen: String?
    /// The invited person's contact sheet (`contact-sheet`, `contact-sheet-long`).
    @State private var contactSheet: Contact?
    /// The connector demo shots (`keys-accounts`, `keys-connector`, `extensions`, `installed`, `who-can-use`).
    @State private var connectorScreen: String?
    /// The topic room demo shots (`topic-routine`, `topic-agents`, `topic-ask`).
    @State private var topicScreen: String?

    func body(content: Content) -> some View {
        content
        .fullScreenCover(isPresented: Binding(get: { agentScreen != nil }, set: { if !$0 { agentScreen = nil } })) {
            if let screen = agentScreen, let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                if screen == "invitee-agent" {
                    DemoInviteeAgentSheet(store: store)
                } else if screen == "call" || screen == "incoming-call" {
                    DemoCallScreen(store: store, incoming: screen == "incoming-call")
                } else {
                    DemoAgentSheet(store: store, screen: screen)
                }
            }
        }
        .kithSheet(isPresented: Binding(get: { shareScreen != nil }, set: { if !$0 { shareScreen = nil } })) {
            if let screen = shareScreen, let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                let routinesPage = ["share-routines-page", "share-routines-page-off", "share-routines-failed", "share-routines-stop"].contains(screen)
                let first = screen == "share-routines-off"
                ShareAgentSheet(store: store, agent: first ? "pip" : "ada", name: first ? "Pip" : "Ada", people: PeopleStore.demo(),
                                created: screen == "share-link" ? DemoScreens.demoInvite : nil, guest: DemoScreens.guestAccounts,
                                routines: DemoScreens.guestRoutines,
                                picked: screen.hasPrefix("share-accounts-") || screen.hasPrefix("share-routines-") ? DemoScreens.peopleShareContactId : nil,
                                page: screen == "share-accounts-page" || screen == "share-accounts-confirm" || routinesPage,
                                confirming: screen == "share-accounts-confirm",
                                stopQuestion: screen == "share-routines-stop" ? .kept(2) : nil, failed: screen == "share-accounts-failed")
                    .personChats(app.personChats)
            }
        }
        .sheet(isPresented: Binding(get: { shareExtScreen != nil }, set: { if !$0 { shareExtScreen = nil } })) {
            if let name = shareExtScreen, let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id),
               let shot = ShareDemo.shot(name) {
                let chats = store.bots.values.filter { !$0.hidden }.sorted { $0.lastAt > $1.lastAt }.map { BotSnapshot(computerId: computer.id, bot: $0) }
                let macs = shot.twoMacs ? [computer.id: computer.name, "demo-second": "Studio"] : [computer.id: computer.name]
                ShareComposeView(content: shot.content, chats: chats, accountId: nil, macNames: macs, lastTarget: nil,
                                 preselected: shot.preselect ? BotReference(accountId: nil, computerId: computer.id, botId: "ada") : nil,
                                 queue: { _ in }, finish: { shareExtScreen = nil }, cancel: { shareExtScreen = nil })
            }
        }
        .kithSheet(isPresented: Binding(get: { youScreen != nil }, set: { if !$0 { youScreen = nil } })) {
            NavigationStack {
                switch youScreen {
                case "you-display": DisplayPage()
                case "you-voice", "you-voice-live":
                    if let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                        VoiceChatSettingsView(pushed: true).environment(store)
                    }
                case "you-privacy": PrivacyPage()
                case "you-hidden", "you-hidden-empty": HiddenAgentsPage()
                case "you-about": AboutPage()
                case "you-notifications", "you-notifications-off": NotificationsSettingsView()
                case "you-widgets": YouView(opening: .widgets)
                case "you-keys": YouView(opening: .keys)
                case "you-bots": YouView(opening: .bots)
                case "you-extensions": YouView(opening: .extensions)
                default: YouView()
                }
            }
                .environment(app).environment(app.accounts).environment(app.account)
        }
        .kithSheet(isPresented: Binding(get: { inviteeJoinScreen != nil }, set: { if !$0 { inviteeJoinScreen = nil } })) {
            if inviteeJoinScreen?.hasPrefix("invitee-name") == true {
                DemoNameStep(screen: inviteeJoinScreen ?? "")
            } else if inviteeJoinScreen == "invitee-wait" {
                InviteWaitView(owner: "Kai", items: DemoScreens.inviteeDemoItems).padding(24).frame(maxHeight: .infinity, alignment: .top)
                    .background(Palette.background)
            } else if inviteeJoinScreen == "invitee-used-other" {
                InviteOtherAccountView(items: DemoScreens.inviteeDemoItems, inviter: "Kai", email: "ben@fastmail.com")
                    .environment(app.account)
            } else {
                InvitePreviewView(
                    model: DemoScreens.inviteePreviewModel(used: inviteeJoinScreen?.hasPrefix("invitee-used") == true),
                    signedIn: inviteeJoinScreen == "invitee-used-in", showsApple: true,
                    demoError: inviteeJoinScreen == "invitee-signin-error" ? "Couldn't sign in. Check your connection and try again." : nil,
                    demoEmail: "ben@fastmail.com", join: {})
                    .environment(app.account)
            }
        }
        .kithSheet(isPresented: Binding(get: { contactSheet != nil }, set: { if !$0 { contactSheet = nil } })) {
            if let contactSheet { ContactSheet(contact: contactSheet) }
        }
        .kithSheet(isPresented: $peopleShareSheet) {
            if let chats = app.personChats {
                ShareWithPersonSheet(store: chats, contactId: DemoScreens.peopleShareContactId, agents: chats.shareable)
            }
        }
        .kithSheet(isPresented: Binding(get: { personScreen != nil }, set: { if !$0 { personScreen = nil } })) {
            if let screen = personScreen, let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                if ["people-share-person", "person-accounts", "person-mute", "person-muted"].contains(screen) {
                    DemoPersonPage(store: store, paused: false, personId: "ben", contactId: DemoScreens.peopleShareContactId).environment(app.accounts)
                        .personChats(app.personChats)
                } else if screen.hasPrefix("person-name") {
                    let own = screen == "person-name"
                    DemoPersonPage(store: store, paused: false, personId: "ada-w",
                                   people: .demoNamed(own ? "Ada Whitlock" : PersonName.nobody, typed: own ? "Ada from pilates" : nil))
                        .environment(app.accounts)
                } else if screen.hasPrefix("person-memory") {
                    DemoPersonMemory(empty: screen == "person-memory-empty")
                } else {
                    DemoPersonPage(store: store, paused: screen == "person-paused" || screen == "person-removed", pushed: screen == "person-pushed").environment(app.accounts)
                }
            }
        }
        .kithSheet(isPresented: Binding(get: { botScreen != nil }, set: { if !$0 { botScreen = nil } })) {
            if let screen = botScreen, let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                DemoBotScreen(store: store, screen: screen).environment(app.accounts)
            }
        }
        .kithSheet(isPresented: Binding(get: { connectorScreen != nil }, set: { if !$0 { connectorScreen = nil } })) {
            if let screen = connectorScreen, let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                switch screen {
                case "keys-accounts", "keys-connector", "keys-connector-signedout", "keys-connector-oauth", "keys-keychain", "keys-onepassword", "keys-managers", "keys-claude", "keys-service": DemoKeysScreen(store: store, screen: screen)
                case "who-can-use": DemoWhoCanUseScreen(store: store)
                case "composio-connect", "composio-connect-fields", "composio-connected", "composio-manage", "composio-manage-signedout":
                    DemoComposioScreen(store: store, screen: screen)
                default: DemoExtensionsScreen(store: store)
                }
            }
        }
        .fullScreenCover(isPresented: Binding(get: { topicScreen != nil }, set: { if !$0 { topicScreen = nil } })) {
            if let screen = topicScreen, let topic = DemoTopics.topic(for: screen), let computer = app.accounts.computers.first,
               let store = app.accounts.store(for: computer.id) {
                RoomScreen(store: store, topicId: topic).background(Palette.background)
            }
        }
        .kithSheet(isPresented: Binding(get: { roomScreen != nil }, set: { if !$0 { roomScreen = nil } })) {
            if let screen = roomScreen, let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                DemoRoomSheet(store: store, screen: screen)
            }
        }
        .overlay {
            // Design token gallery for screenshots: launch with -kithTokenGallery.
            if ProcessInfo.processInfo.arguments.contains("-kithTokenGallery") { KithTokenGallery() }
            if ProcessInfo.processInfo.arguments.contains("-kithComponentGallery") { KithComponentGallery() }
            if DemoScreens.name == "page-kit" { PageKitGallery() }
            if let screen = DemoScreens.name, screen.hasPrefix("page-host-") { PageHostDemo(name: screen) }
            if DemoScreens.name == "inner-page" { InnerPageGallery() }
            if DemoScreens.name == "inner-page-root" { InnerPageGallery(.root) }
            if DemoScreens.name == "inner-page-one" { InnerPageGallery(computers: 1) }
            if DemoScreens.name == "inner-page-thing" { InnerPageGallery(.thing) }
            if DemoScreens.name == "inner-page-times" { InnerPageGallery(.times) }
            if DemoScreens.name == "inner-page-states" { InnerPageGallery(.states) }
            if DemoScreens.name == "feed-page-reader" { FeedPageReaderDemo() }
            if DemoScreens.name == "done-marks" { DoneMarksGallery() }
            if DemoScreens.name == "limit-cards" { LimitCardGallery() }
            if let screen = DemoScreens.name, screen.hasPrefix("connect-") { ConnectCardGallery(name: screen) }
            if DemoScreens.name == "follow-up-chip", let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                FollowUpChipDemo(store: store)
            }
            if DemoScreens.name == "people-menu" { DemoComposeMenu() }
            if let mode = ProfileImagePickerPreview.mode { ProfileImagePickerPreview.view(mode).background(Palette.background) }
            // First-run and pairing shots sit over the demo account's home: `-kithDemoScreens pairing-<welcome|scan|install|success|error>`.
            if DemoScreens.name == "notif-preprompt" {
                NotificationsPrePromptView(owner: "Kai", agent: "Ada", turnOn: {}, notNow: {}).background(Palette.background)
            }
            // Add a Mac, as the sheet over Computers: `add-mac`, `add-mac-paste`, `add-mac-error`, `add-mac-success`.
            if DemoScreens.name?.hasPrefix("add-mac") == true {
                AddMacSheet()
                    .environment(app)
                    .environment(app.account)
                    .background(Palette.background)
            }
            if let screen = DemoScreens.name, screen.hasPrefix("pairing-") {
                Group {
                    if screen == "pairing-welcome" { WelcomeView {} } else { PairingView(onSkip: {}) { BackButton {} } }
                }
                .environment(app)
                .environment(app.account)
                .background(Palette.background)
            }
        }
        .task {
            // Simulator/UI-test pairing: SIMCTL_CHILD_KITH_PAIR_URL=kith://pair?...
            if let s = ProcessInfo.processInfo.environment["KITH_PAIR_URL"], let p = Pairing(string: s) {
                _ = try? await app.pair(p)
            }
            if ProcessInfo.processInfo.environment["KITH_OPEN_USAGE"] != nil { app.showUsage = true }
            // Screenshots: You, opened on the Widgets & Live Activities page.
            if ProcessInfo.processInfo.environment["KITH_STATE_SURFACE"] != nil { youScreen = "you-widgets" }
            if ProcessInfo.processInfo.environment["KITH_OPEN_SETTINGS"] != nil { youScreen = "you" }
            if ProcessInfo.processInfo.environment["KITH_OPEN_COMPUTERS"] != nil { app.showComputers = true }
            // Screenshots: KITH_OPEN_URL=kith://bot/<botId>?scope=local&computer=<id>, without the system prompt.
            if let s = ProcessInfo.processInfo.environment["KITH_OPEN_URL"], let url = URL(string: s) {
                try? await Task.sleep(for: .seconds(1))
                app.open(url)
            }
            if let screen = DemoScreens.name {
                // One case per demo screen: later redesign PRs add theirs here.
                try? await Task.sleep(for: .seconds(1))
                switch screen {
                case "settings": youScreen = "you"
                case "computers", "computers-bottom", "account", "account-devices", "machine",
                     "computer-one", "computer-one-bottom", "computer-rename", "computer-busy", "computer-offline", "computer-denied": app.showComputers = true
                case "problem": youScreen = "you"
                case "widgets", "widgets-scrolled": youScreen = "you-widgets"
                case "chat", "asks-chat", "task-owner", "task-owner-open", "task-invitee", "chatbugs", "chatbugs-scroll", "mermaid", "news", "mainchat", "mainchat-top":
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: DemoScreens.chatBotId)
                    }
                case "feed-open-message", "feed-message-gone":
                    // The tap on the post, driven here at launch (the chat opens on the post's message). No wait: the wash and the
                    // capsule are held for the shot (`FocusJump.holdsForShots`), so the shot never races a clock.
                    if let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                        store.jump(chat: DemoScreens.chatBotId, entry: screen == "feed-message-gone" ? "removed-entry" : DemoScreens.feedTargetEntry)
                        app.openBot(BotReference(accountId: nil, computerId: computer.id, botId: DemoScreens.chatBotId))
                    }
                case "botguest-chat", "botguest-thread", "botguest-chat-other", "botguest-thread-other":
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: DemoScreens.botGuestChatId)
                        if screen.hasPrefix("botguest-thread") {
                            app.accounts.store(for: computer.id)?.pendingThread = PendingThread(chat: DemoScreens.botGuestChatId, root: DemoScreens.botGuestRoot)
                        }
                    }
                case "botguest-detail": botScreen = screen
                case "keys-access", "keys-key", "keys-replace", "keys-states":
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: "ada")
                    }
                case "keys-list", "keys-empty", "keys-error":
                    // You finds the owned computer through the selection; without one the pushed page never gets a store.
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: "ada")
                    }
                    youScreen = "you-keys"
                case "keys-accounts", "keys-connector", "keys-connector-signedout", "keys-connector-oauth", "keys-keychain", "keys-onepassword", "keys-managers", "keys-claude", "keys-service", "extensions", "extensions-end", "chat-apps", "extensions-skills", "extensions-connectors", "installed", "who-can-use",
                     "composio-apps", "composio-connect", "composio-connect-fields", "composio-connected", "composio-manage", "composio-manage-signedout": connectorScreen = screen
                case "room-turns", "room-working", "room-stopped", "room-spent", "room-grok", "room-add", "room-info", "room-invite",
                     "room-project", "room-project-none", "room-project-sheet", "room-project-confirm", "room-project-info", "room-editor-people",
                     "room-people", "room-people-info", "room-people-reply", "room-people-notice", "room-people-notice-after",
                     "room-people-at", "room-people-at-in", "room-people-links", "room-people-edges":
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: DemoScreens.roomId)
                    }
                    if screen == "room-add" || screen == "room-info" || screen == "room-project-info" || screen == "room-editor-people" || screen == "room-people-info" {
                        try? await Task.sleep(for: .seconds(1))
                        roomScreen = screen
                    }
                case "topic-routine", "topic-agents", "topic-ask": topicScreen = screen
                case "feed-open-room":
                    // A Feed post from a topic room: the room opens with the post's message centred.
                    if let computer = app.accounts.computers.first, let store = app.accounts.store(for: computer.id) {
                        store.jump(chat: DemoTopics.agents, entry: DemoTopics.feedTargetEntry)
                        topicScreen = screen
                    }
                case "share-chat":
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: "ada")
                    }
                case "invitee-invite", "invitee-wait", "invitee-used", "invitee-used-in", "invitee-used-other", "invitee-signin-error",
                     "invitee-name", "invitee-name-filled", "invitee-name-skip", "invitee-name-no-photos":
                    inviteeJoinScreen = screen
                case "share-sheet", "share-link": shareScreen = screen
                case _ where screen.hasPrefix("share-ext-"): shareExtScreen = screen
                case "person", "person-paused", "person-pushed", "person-removed", "people-share-person", "person-accounts", "person-mute", "person-muted", "person-name", "person-name-guest": personScreen = screen
                case "share-accounts-off", "share-accounts-on", "share-accounts-failed", "share-accounts-page", "share-accounts-confirm": shareScreen = screen
                case _ where screen.hasPrefix("share-routines-"): shareScreen = screen
                case "people-share-sheet", "people-share-removed", "people-share-deleted", "people-share-outbox-removed", "people-share-outbox-why", "people-share-owner", "people-share-opened", "people-share-receiver", "people-share-stopped", "people-share-outbox":
                    app.accounts.selection = PersonChatRoute.ref(DemoScreens.peopleShareContactId)
                    if screen == "people-share-sheet" || screen == "people-share-removed" {
                        try? await Task.sleep(for: .seconds(1))
                        peopleShareSheet = true
                    }
                case "person-agents-owner", "person-agents-invitee":
                    app.accounts.selection = PersonChatRoute.ref(DemoScreens.personAgentsContactId)
                case "people-scan": app.openAddPeople(tab: .scan)
                case "people-code", "people-code-photo", "people-added-banner": app.openAddPeople(tab: .code)
                case "people-confirm":
                    // A link asks first, on its own over the home screen.
                    app.openLinkAdd(code: DemoPeopleCloud.benCode)
                case "reply-agent-composer", "reply-agent-sent", "reply-agent-sent-long", "reply-group-composer", "reply-group-sent",
                     "reply-member-group-composer", "reply-member-group-sent", "reply-group-new-session":
                    let chat = screen.hasPrefix("reply-member-group") ? DemoScreens.inviteeGroupId
                        : screen.hasPrefix("reply-group") ? DemoScreens.replyGroupId : DemoScreens.chatBotId
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: chat)
                    }
                case "reply-person-sent", "reply-person-composer": app.accounts.selection = PersonChatRoute.ref("ben")
                case "people-added-line", "people-added-line-nameless", "people-added-chat":
                    app.accounts.selection = PersonChatRoute.ref(DemoScreens.peopleAddedContactId)
                case "you", "usage", "routines": youScreen = screen
                case "you-voice", "you-voice-live":
                    // The live shot shows the provider's cards; the other keeps the on-device engine.
                    UserDefaults.standard.set(screen == "you-voice-live" ? VoiceProvider.openAI.rawValue : "device", forKey: "callEngine")
                    youScreen = screen
                case "invitee-you", "invitee-you-sharer", "invitee-leave-confirm", "invitee-leave-leaving", "invitee-leave-failed", "invitee-leave-partial", "invitee-leave-toast", "you-scrolled", "you-computer", "you-switch", "you-switch-add", "you-signout", "you-bots", "you-display", "you-privacy", "you-hidden", "you-hidden-empty", "you-about", "you-notifications", "you-notifications-off", "you-extensions", "you-name", "you-noname", "you-name-edit", "you-name-failed", "invitee-you-noname": youScreen = screen
                case "invitee-agent": agentScreen = screen
                case _ where screen.hasPrefix("invitee-accounts-you"): youScreen = screen
                case _ where screen.hasPrefix("invitee-accounts-"): agentScreen = "invitee-agent"
                case "invitee-group", "invitee-group-add", "invitee-group-invite", "invitee-group-asked", "invitee-group-unsent",
                     "invitee-group-people", "invitee-group-people-info", "invitee-group-people-info-muted", "invitee-group-people-card",
                     "invitee-group-people-notice", "invitee-group-people-notice-after", "invitee-group-people-at",
                     "invitee-group-people-links", "invitee-group-people-edges", "invitee-group-people-joins":
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: DemoScreens.inviteeGroupId)
                    }
                    if screen == "invitee-group-add" || screen == "invitee-group-invite" || screen.hasPrefix("invitee-group-people-info") || screen == "invitee-group-people-card" {
                        try? await Task.sleep(for: .seconds(1))
                        roomScreen = screen
                    }
                case _ where screen.hasPrefix("catch-up"):
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: DemoScreens.inviteeGroupId)
                    }
                case "invitee-welcome-group", "invitee-welcome-agent":
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: DemoScreens.inviteeWelcomeChat)
                    }
                case "person-memory", "person-memory-empty": personScreen = screen
                case "bots-share": shareScreen = "share-sheet"
                case "bots-settings", "bots-empty", "bots-edit", "bots-invite", "bots-result", "bots-detail", "bots-page", "bots-remove": botScreen = screen
                case "agent", "agent-memory", "agent-memory-history", "agent-settings", "agent-advanced", "agent-permissions", "agent-keys", "agent-keys-give", "agent-keys-new", "agent-topics", "agent-people", "agent-routines", "agent-connectors", "agent-end", "agent-hidden", "agent-delete-confirm", "call", "incoming-call": agentScreen = screen
                case "agent-accounts", "agent-backups", "agent-advanced-more": agentScreen = screen
                case "contact-sheet", "contact-sheet-long":
                    contactSheet = Self.demoContact(long: screen == "contact-sheet-long")
                case "room-info-bot":
                    if let computer = app.accounts.computers.first {
                        app.accounts.selection = BotReference(accountId: nil, computerId: computer.id, botId: DemoScreens.roomId)
                    }
                    try? await Task.sleep(for: .seconds(1))
                    roomScreen = screen
                default: break // "crew", "crew-typing" and "board" (BotListView opens its Board tab) are the root
                }
            }
            await LiveActivities.shared.previewIfRequested()
            if ProcessInfo.processInfo.environment["KITH_OPEN_SCREEN"] != nil {
                try? await Task.sleep(for: .seconds(2))
                app.currentStore?.screenRequest = ScreenRequest()
            }
        }
    }
}

extension DebugHooks {
    /// Jasmine, who invited the person, with an iPhone, a Mac and a computer sealed to (the invitee's view).
    static func demoContact(long: Bool) -> Contact {
        let day: Int64 = 86_400_000
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        func device(_ platform: String, _ name: String, ago: Int64) -> DirectoryDevice {
            DirectoryDevice(userId: "jasmine", key: "k", boxKey: "b", boxSig: "s", platform: platform, name: name, addedAt: now - ago * day)
        }
        let name = long ? "Alexandria Montgomery-Featherstonehaugh" : "Jasmine"
        return Contact(contactId: "jasmine", other: ContactPerson(userId: "jasmine", name: name), role: .inviter, epoch: 1, base: 0, live: true,
                       directory: ContactDirectory(devices: [device("ios", "Phone", ago: 40), device("macos", "Mac", ago: 12)],
                                                   computers: [DirectoryComputer(userId: "jasmine", computerId: "c", signKey: "k", boxKey: "b")]))
    }
}

#endif

/// One `AccountStore` per account context: switching accounts retires the old one so
/// in-flight work can't land on another user's screen or storage.
@MainActor
@Observable
final class AppStore {
    static let shared = AppStore()
    let account: AccountSession
    private(set) var accounts: AccountStore
    /// The signed-in account's cloud; nil when signed out or the build has no cloud.
    private(set) var cloud: CloudClient?
    /// This account's person chats; nil when signed out, without a cloud, or without a device key.
    private(set) var personChats: PersonChatStore?
    private(set) var contextID: String
    /// Bumped by Start over so the whole UI is rebuilt, even though the local context keeps its id.
    private(set) var generation = 0
    /// The Computers sheet (profile menu, `kith://computers`).
    var showComputers = false
    /// The Settings sheet (profile menu).
    var showSettings = false
    /// Settings opens on its Widgets & Live Activities page (a screenshot hook).
    var openWidgets = false
    /// Which rows Crew shows (All, People, Agents, Groups). Kept here so You's People card can close You and open Crew on People.
    var crewFilter = DemoScreens.name == "crew-people" ? CrewFilter.people : CrewFilter.all
    /// The usage limits sheet (profile menu, `kith://usage`).
    var showUsage = false
    /// Set by the You page's People card: the Chat list switches to its People chip, then clears it.
    var showPeopleChat = false
    /// The computer whose marketplace is open.
    var marketplace: ComputerID?
    /// A guest's permission request opened from its push, shown as a sheet on the computer it belongs to.
    var guestPrompt: BotReference?
    /// A snoozed call's notification was tapped: the agent whose call to open.
    var callBack: BotReference?
    /// A call answered from the system call UI: the voice call to show. Cleared when it is hung up there.
    private(set) var answeredCall: AnsweredCallRef?

    func openAnsweredCall(_ call: AnsweredCallRef) { answeredCall = call }

    func closeAnsweredCall(_ call: AnsweredCallRef) { if answeredCall == call { answeredCall = nil } }

    /// The voice call is over (here or in the system UI): forget it and end the system call.
    func answeredCallEnded(computerId: ComputerID, callId: String) {
        if answeredCall?.computerId == computerId, answeredCall?.callId == callId { answeredCall = nil }
        CallCoordinator.shared.voiceCallEnded(computerId: computerId, callId: callId)
    }
    /// An invite link being joined, shown as a sheet.
    private(set) var inviteJoin: InviteJoinModel?
    /// The Add people sheet (the pencil menu, My code on You, a contact link or scan), shown above everything.
    private(set) var addPeople: AddPeopleModel?
    /// An opened contact link, asking before it adds: its own card over the current screen, not the Add people sheet.
    private(set) var linkAdd: AddPeopleModel?
    /// A contact code opened while signed out: it waits for sign-in, as an invite link does.
    private var pendingContactCode: String?
    /// Set once the invitee has landed in their chat: the notifications pre-prompt shows then, once.
    private(set) var invitePrompt: InvitePrompt?

    struct InvitePrompt: Equatable {
        var owner: String
        var agent: String
    }

    /// The invite sheet has opened the person's chat. The prompt waits for the sheet to finish closing.
    func landedFromInvite(owner: String, agent: String) {
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(600))
            invitePrompt = InvitePrompt(owner: owner, agent: agent)
        }
    }

    private init() {
        let session = AccountSession()
        let storage = SharedStore.Context(accountID: session.userID)
        SharedStore.activeAccountID = session.userID
        account = session
        Analytics.shared.userID = { [session] in session.userID }
        CrashReports.shared.start()
        contextID = storage.id
        #if DEBUG
        // Screenshots in CI have no host: `-kithDemoScreens <name>` swaps in a fixed account (see DemoScreens).
        if DemoScreens.active {
            (accounts, cloud) = (AccountStore.demo(storage: storage), nil)
            if DemoScreens.isPersonAgents { personChats = DemoScreens.personAgentsStore() }
            if DemoScreens.isPeopleAdded { personChats = DemoScreens.peopleAddedStore() }
            if DemoScreens.isPeopleShare { personChats = DemoScreens.peopleShareStore() }
            if DemoScreens.name == "crew-people" { personChats = DemoScreens.crewPeopleStore() }
            if DemoScreens.name == "reply-person-sent" { personChats = DemoScreens.replyPersonStore() }
            if DemoScreens.name == "reply-person-composer" { personChats = DemoScreens.replyPersonStore(composer: true) }
            return
        }
        #endif
        (accounts, cloud) = Self.makeAccounts(storage, session: session)
        personChats = Self.makePersonChats(storage, cloud: cloud)
    }

    var storage: SharedStore.Context { accounts.storage }

    /// The computer the Usage tab, widgets and "open screen" links act on: the last active one.
    var currentStore: BotStore? {
        // Usage, plugins and the screen are the owner's: a computer joined by invite is never the one they act on.
        let owned = Set(accounts.ownedComputers.map(\.id))
        let last = accounts.storage.lastComputerId.flatMap { owned.contains($0) ? $0 : nil }
        return last.flatMap(accounts.store(for:))
            ?? accounts.ownedComputers.first.flatMap { accounts.store(for: $0.id) }
    }

    func switchAccount(to userID: String?) {
        let storage = SharedStore.Context(accountID: userID)
        guard storage.id != contextID else { return }
        accounts.retire()
        // One account's You numbers must never show under another's.
        YouSummary.forgetAll()
        SpendSection.forgetAll()
        PushRegistrar.shared.deactivate()
        LiveActivities.shared.endAll()
        SharedStore.activeAccountID = userID
        storage.bots = []
        contextID = storage.id
        showComputers = false
        showSettings = false
        showUsage = false
        marketplace = nil
        guestPrompt = nil
        addPeople = nil
        linkAdd = nil
        (accounts, cloud) = Self.makeAccounts(storage, session: account)
        personChats = Self.makePersonChats(storage, cloud: cloud)
        BotsWidgetFeed.reset()
        WidgetCenter.shared.reloadAllTimelines()
        // A contact link opened before sign-in is added now, to the account that just signed in.
        if let code = pendingContactCode, userID != nil { openContact(code: code) }
    }

    /// Signing out forgets this account on this iPhone: its device keys, computers and caches (spec §3.2).
    func signOut() async {
        guard let userID = account.userID else { return }
        // Sent first so it still counts toward the account.
        Analytics.shared.capture(.signedOut)
        await account.signOut()
        guard account.userID != userID, !account.accounts.contains(where: { $0.id == userID }) else { return }
        // Retire its stores first: a retiring store saves its cache one last time.
        switchAccount(to: account.userID)
        SharedStore.Context(accountID: userID).erase()
        PersonChatFile.erase(contextID: SharedStore.Context(accountID: userID).id)
        ChatDonation.forgetAll()
    }

    /// The delete in progress: above the account's stores, which go before its result is read.
    let deletion = AccountDeletion()

    /// Opens the delete question for the signed-in account.
    func askToDeleteAccount() async {
        guard let userID = account.userID, let cloud else { return }
        let owned = accounts.ownedComputers
        let stores = owned.compactMap { accounts.store(for: $0.id) }
        let shared = accounts.computers.contains { accounts.role(for: $0.id) == .member }
        let account = account
        await deletion.ask(userID: userID, macs: owned.map(\.name), shared: shared, steps: AccountDeletionSteps(
            preview: { try await cloud.deletePreview() },
            linked: { await Self.linkedChats(stores, computers: owned.count) },
            delete: { try await cloud.deleteMe(userId: userID, appleCode: $0) },
            stillHeld: { await account.holds(userID) },
            forget: { [weak self] in await self?.forgetDeleted(userID) }))
    }

    /// Who linked a chat app on the account's computers: only the computers know, and one that is off or older can't say.
    private static func linkedChats(_ stores: [BotStore], computers: Int) async -> ([LinkedPerson], Bool) {
        var found: [String: LinkedPerson] = [:]
        var all = stores.count == computers
        for store in stores {
            guard let client = store.client, let listed: ListedHostPeople = try? await client.call("people", timeout: 3),
                  listed.people.allSatisfy({ $0.chats != nil }) else {
                all = false
                continue
            }
            for person in listed.people where !person.revoked {
                guard let chats = person.chats, !chats.isEmpty else { continue }
                found[person.userId ?? person.personId] = LinkedPerson(name: person.name, chats: chats)
            }
        }
        return (found.values.sorted { $0.name < $1.name }, all)
    }

    /// What Sign out does, for an account that no longer exists: its stores, keys and cache leave this iPhone. Answers
    /// with the account that took over.
    private func forgetDeleted(_ userID: String) async -> String? {
        await account.forget(userID)
        switchAccount(to: account.userID)
        SharedStore.Context(accountID: userID).erase()
        PersonChatFile.erase(contextID: SharedStore.Context(accountID: userID).id)
        ChatDonation.forgetAll()
        return account.userID == nil ? nil : (account.email ?? "your other account")
    }

    /// Settings → Start over: signs out of every account and forgets every computer, key and cache
    /// on this iPhone, then shows the welcome again. The computers keep their bots and chats.
    func startOver() async {
        let userIDs = account.accounts.map(\.id)
        await account.signOutAll()
        accounts.retire()
        YouSummary.forgetAll()
        SpendSection.forgetAll()
        PushRegistrar.shared.deactivate()
        LiveActivities.shared.endAll()
        ChatDonation.forgetAll()
        for id in userIDs {
            SharedStore.Context(accountID: id).erase()
            PersonChatFile.erase(contextID: SharedStore.Context(accountID: id).id)
        }
        let storage = SharedStore.Context(accountID: nil)
        storage.erase()
        storage.bots = []
        SharedStore.activeAccountID = nil
        UserDefaults.standard.set(false, forKey: "onboardingCompleted")
        showComputers = false
        showSettings = false
        showUsage = false
        account.showSwitcher = false
        marketplace = nil
        contextID = storage.id
        (accounts, cloud) = Self.makeAccounts(storage, session: account)
        personChats = Self.makePersonChats(storage, cloud: cloud)
        generation += 1
        BotsWidgetFeed.reset()
        WidgetCenter.shared.reloadAllTimelines()
    }

    func pair(_ pairing: Pairing) async throws -> Computer {
        let computer = try await accounts.pair(pairing, deviceName: UIDevice.current.name, platform: "ios")
        Analytics.shared.capture(.computerPaired, ["via": "qr", "computer": Analytics.computerTag(computer.id)])
        return computer
    }

    func open(_ link: URL) {
        let url = link
        if url.scheme == Bundle.main.bundleIdentifier {
            Task { await account.handle(url) }
            return
        }
        if ContactLink.isPageLink(url) {
            // `/p/<code>` on kithbot.app is a contact code; another host's is not ours.
            guard url.host()?.lowercased() == "kithbot.app" else { return }
            guard let code = ContactLink.code(in: url, scheme: AppEnvironment.current.urlScheme) else {
                accounts.lastError = "That link isn't valid. Ask for a new one."
                return
            }
            openContact(code: code)
            return
        }
        if url.scheme?.lowercased() == "https", let invite = InviteLink(url, scheme: AppEnvironment.current.urlScheme) {
            // `/i/...`, or a pasted `/join` with its invite in the fragment.
            joinInvite(invite)
            return
        }
        if InviteLink.isPageLink(url) {
            // A broken `/i/...` link says so; any other https link stays ignored.
            accounts.lastError = "That invite link isn't valid. Ask for a new one."
            return
        }
        guard let scheme = url.scheme, AppEnvironment.current.accepts(scheme: scheme) else { return }
        switch url.host() {
        case "invite":
            guard let invite = InviteLink(url, scheme: scheme) else {
                accounts.lastError = "That invite link isn't valid. Ask for a new one."
                return
            }
            joinInvite(invite)
        case "contact":
            // The /p/ page's Open in Kith button.
            guard let code = ContactLink.code(in: url, scheme: scheme) else {
                accounts.lastError = "That link isn't valid. Ask for a new one."
                return
            }
            openContact(code: code)
        case "pair":
            // Scanned with the Camera app: pair right away.
            let accounts = accounts
            Task {
                do { _ = try await pair(try Pairing.parse(url)) } catch { accounts.lastError = error.localizedDescription }
            }
        case "bot":
            guard let ref = storage.reference(from: url), accounts.store(for: ref.computerId) != nil else { return }
            openBot(ref)
        case "crew", "chat":
            // The Chat page is home: closing the open chat lands on it (the tab state lives in RootView).
            accounts.selection = nil
        case "plugins":
            accounts.selection = nil
            marketplace = currentStore?.computer.id
        case "usage":
            accounts.selection = nil
            showUsage = true
        case "computers":
            accounts.selection = nil
            showComputers = true
        case "screen":
            currentStore?.screenRequest = ScreenRequest()
        default:
            break
        }
    }

    /// Opens a bot's chat. An agent's card lane, or a chat the account has no bot for on a computer it owns (a guest's),
    /// is not a chat: its push is for the request waiting there, which shows as a card.
    func openBot(_ ref: BotReference) {
        if accounts.opensGuestPrompt(ref) {
            accounts.selection = nil
            guestPrompt = ref
        } else {
            accounts.selection = ref
        }
    }

    /// A tapped banner about a person's message: the group, at that message. A group they are no longer in closes back
    /// to the list.
    func openMessage(_ ref: BotReference, entry: String?) {
        guard let store = accounts.store(for: ref.computerId) else { return }
        if let entry { store.jump(chat: ref.botId, entry: entry) }
        openBot(ref)
        guard !store.isOwner else { return }
        store.openedFromNotice(ref.botId) { [weak accounts] in accounts?.closeChat(ref.botId, on: ref.computerId) }
    }

    /// Sends what the share sheet queued (ShareExtension) into the chosen chats, then opens the last one. A share for
    /// a computer this account no longer has can't go anywhere and is dropped with the expired ones.
    func deliverShares() {
        let context = storage
        let shareFiles = ShareFiles.appGroup
        var done = Set<String>()
        var last: BotReference?
        for share in context.pendingShares {
            if share.isExpired(at: .now) || share.target.accountId != context.accountID {
                done.insert(share.id)
            } else if let store = accounts.store(for: share.target.computerId) {
                // Mapped, not read: a video is not held in memory until it is uploaded. A file that is gone is left out.
                let files = share.files.compactMap { file in
                    shareFiles.url(for: file).flatMap { try? Data(contentsOf: $0, options: .mappedIfSafe) }
                        .map { OutgoingFile(name: file.name, data: $0) }
                }
                if !share.text.isEmpty || !files.isEmpty { store.send(share.text, to: share.target.botId, files: files) }
                done.insert(share.id)
                last = share.target
            } else if !accounts.computers.contains(where: { $0.id == share.target.computerId }) {
                done.insert(share.id)
            }
        }
        context.clearShares(ids: done, files: shareFiles)
        shareFiles.removeStale()
        if let last { openBot(last) }
    }

    /// The same link opened twice shows the join that is already running.
    private func joinInvite(_ link: InviteLink) {
        if let current = inviteJoin, current.link == link {
            current.start()
            return
        }
        inviteJoin?.cancel()
        let model = InviteJoinModel(link: link, app: self)
        inviteJoin = model
    }

    /// The cloud Add people talks to: the signed-in account's, or the demo's in a demo shot.
    private var addPeopleCloud: (any PeopleCodesCloud)? {
        #if DEBUG
        if DemoScreens.active { return DemoPeopleCloud() }
        #endif
        return cloud
    }

    var canAddPeople: Bool { addPeopleCloud != nil }

    /// Opens the Add people sheet on a tab (or switches the open one to it).
    func openAddPeople(tab: AddPeopleModel.Tab = .scan) {
        if let addPeople {
            addPeople.tab = tab
            return
        }
        addPeople = makeAddPeople(tab: tab)
    }

    private func makeAddPeople(tab: AddPeopleModel.Tab) -> AddPeopleModel? {
        guard let people = addPeopleCloud else { return nil }
        var name = account.displayName
        #if DEBUG
        if DemoScreens.active { name = DemoPeopleCloud.myName }
        #endif
        return AddPeopleModel(cloud: people, myUserId: account.userID, myName: name, chats: personChats, tab: tab, store: storage) { [weak self] contactId in
            self?.accounts.selection = PersonChatRoute.ref(contactId)
        }
    }

    func closeAddPeople() { addPeople = nil }

    func closeLinkAdd() { linkAdd = nil }

    /// A contact link: the confirm card over the current screen. Cancel adds nothing.
    func openLinkAdd(code: String) {
        guard let model = makeAddPeople(tab: .code) else { return }
        addPeople = nil
        linkAdd = model
        Task { await model.open(code: code, via: .link) }
    }

    /// A code from a link: the confirm card asks before adding. Signed out, it waits for sign-in.
    private func openContact(code: String) {
        guard account.isSignedIn, addPeopleCloud != nil else {
            pendingContactCode = code
            return
        }
        pendingContactCode = nil
        openLinkAdd(code: code)
    }

    /// Closing the sheet keeps a waiting join going on its own: the token is kept, and connecting proves it.
    func closeInviteJoin() {
        inviteJoin?.cancel()
        inviteJoin = nil
    }

    /// Person chats need the account's cloud and this device's keys; the local (signed-out) context has none.
    private static func makePersonChats(_ storage: SharedStore.Context, cloud: CloudClient?) -> PersonChatStore? {
        guard let cloud, let userId = storage.accountID, let identity = try? DeviceIdentity.load(context: storage) else { return nil }
        let store = PersonChatStore(cloud: cloud, sealer: PersonChatCodec(identity: identity, userId: userId), disk: PersonChatFile(contextID: storage.id))
        // The notification extension can't ask the cloud who a message is from: it reads the name from here.
        store.onContacts = { storage.personNames = Dictionary(uniqueKeysWithValues: $0.map { ($0.contactId, PersonChatNames.display($0)) }) }
        return store
    }

    private static func makeAccounts(_ storage: SharedStore.Context, session: AccountSession) -> (AccountStore, CloudClient?) {
        let identity = storage.accountID == nil ? nil : try? DeviceIdentity.load(context: storage)
        let cloud = session.cloudClient(for: storage.accountID, identity: identity)
        let accounts = AccountStore(storage: storage, cloud: cloud)
        accounts.onConnected = { store in
            PushRegistrar.shared.syncDevice(with: store)
            store.onUsageChanged = { _, _ in WidgetCenter.shared.reloadTimelines(ofKind: "KithUsage") }
        }
        accounts.onCallEvent = { computerId, event in CallCoordinator.shared.handle(event, computerId: computerId) }
        accounts.onCallCatchUp = { computerId, ringing in CallCoordinator.shared.endStale(computerId: computerId, ringing: ringing) }
        accounts.onBotUpdated = { ref, bot in LiveActivities.shared.update(ref, bot: bot) }
        accounts.onRosterChanged = { roster in
            BotsWidgetFeed.update(roster, storage: storage)
            if roster.isEmpty {
                LiveActivities.shared.endAll()
                WidgetCenter.shared.reloadAllTimelines()
            }
        }
        accounts.onSent = { [weak accounts] ref, bot, progress in
            guard let store = accounts?.store(for: ref.computerId) else { return }
            LiveActivities.shared.sent(ref, bot: bot, progress: progress, store: store)
        }
        if let cloud {
            // The Add people QR would wait on this code: fetch it once now into the account's cache.
            if storage.myCode == nil { Task { if let code = try? await cloud.myCode() { storage.myCode = code } } }
            // Signed in: make this iPhone known to the account, then list its computers.
            Task { [weak accounts] in
                do {
                    try await cloud.registerDevice(name: UIDevice.current.name, platform: .ios, userId: storage.accountID)
                    await PushRegistrar.shared.syncCloud(cloud)
                } catch let error as CloudError where !error.isTransient {
                    accounts?.lastError = error.localizedDescription
                } catch {
                    // Transient (network, busy cloud, token not ready): the next launch registers again.
                }
                await accounts?.refreshCloud()
            }
        }
        return (accounts, cloud)
    }

    /// Takes back this iPhone's account access to a computer (its grant), and forgets the computer here.
    /// Also the way out when an earlier install was approved but this one never checked the code.
    func revokeAccess(_ id: ComputerID) async {
        guard let cloud else { return }
        let accounts = accounts
        do {
            let identity = try DeviceIdentity.load(context: accounts.storage)
            if let device = try await cloud.devices().first(where: { $0.deviceKey == identity.publicKey }) {
                for grant in try await cloud.grants(id) where grant.deviceId == device.deviceId {
                    try await cloud.revokeGrant(id, grantId: grant.grantId)
                }
            }
            accounts.forget(id)
            await accounts.refreshCloud()
        } catch {
            accounts.lastError = error.localizedDescription
        }
    }
}

extension AppStore {
    /// Ends this account's own membership on each of a sharer's computers (see `MemberLeave`). Unlike `revokeAccess`,
    /// which only takes back this iPhone's grant, this ends the person's membership for all their devices.
    func leave(_ targets: [MemberLeave.Target], owner: String) async -> MemberLeave.Outcome {
        guard let cloud else { return .failed(MemberLeaveWords.refused(owner: owner)) }
        return await MemberLeave.leave(targets, owner: owner, deps: AppLeaveDeps(cloud: cloud, accounts: accounts))
    }
}

@MainActor
private struct AppLeaveDeps: MemberLeaveDeps {
    let cloud: CloudClient
    let accounts: AccountStore

    func leave(_ computer: ComputerID, membershipId: String) async throws { try await cloud.leaveComputer(computer, membershipId: membershipId) }
    func forget(_ computer: ComputerID) { accounts.forget(computer) }
    func refresh() async { await accounts.refreshCloud() }
}

/// A call answered in the system call UI, for the in-app voice call that follows.
struct AnsweredCallRef: Equatable {
    let computerId: ComputerID
    let botId: String
    let callId: String
}

final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        let open = UNNotificationAction(identifier: "openConversation", title: "Open conversation", options: [.foreground])
        let review = UNNotificationAction(identifier: "reviewRequest", title: "Review request", options: [.foreground])
        // Early, so a killed app is woken by a VoIP push.
        CallCoordinator.shared.start()
        UNUserNotificationCenter.current().setNotificationCategories([
            // A call's alert fallback (a phone with no VoIP ticket): a tap opens the ringing call, or else the chat.
            UNNotificationCategory(identifier: "call", actions: [open], intentIdentifiers: []),
            UNNotificationCategory(identifier: "done", actions: [open], intentIdentifiers: []),
            UNNotificationCategory(identifier: "needsInput", actions: [review], intentIdentifiers: []),
            UNNotificationCategory(identifier: "failed", actions: [open], intentIdentifiers: []),
            UNNotificationCategory(identifier: MessagePush.category, actions: [open], intentIdentifiers: []),
        ])
        #if DEBUG
        PushRegistrar.shared.verifyDeliveryIfRequested()
        #endif
        return true
    }

    /// Portrait, except while the screen viewer is open.
    func application(_ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?) -> UIInterfaceOrientationMask {
        OrientationLock.mask
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        Task { @MainActor in PushRegistrar.shared.didRegister(token: deviceToken) }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                          withCompletionHandler completionHandler: @escaping @Sendable () -> Void) {
        let content = response.notification.request.content
        let tap = PushTap(category: content.categoryIdentifier, info: content.userInfo)
        let callsBack = CallSnooze.isCallBack(content.userInfo)
        // UIKit saves application state from this completion. The async delegate
        // bridge can complete off the main thread even after MainActor.run.
        Task { @MainActor in
            defer { completionHandler() }
            guard let tap else { return }
            // Only open it in the account it was sent to, on a computer that account still has.
            let accounts = AppStore.shared.accounts
            guard tap.context == accounts.storage.id, accounts.store(for: tap.computerId) != nil else { return }
            let ref = BotReference(accountId: accounts.accountId, computerId: tap.computerId, botId: tap.botId)
            if callsBack { AppStore.shared.callBack = ref }
            else if tap.isMessage { AppStore.shared.openMessage(ref, entry: tap.entryId) }
            else { AppStore.shared.openBot(ref) }
        }
    }

    /// Only a person's message shows while the app is open, and not over its own chat; the rest is already live on
    /// screen. A second push for a message already shown stays quiet.
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        let content = notification.request.content
        guard content.categoryIdentifier == MessagePush.category,
              let ctx = content.userInfo["ctx"] as? String,
              let computerId = content.userInfo["computerId"] as? String,
              let botId = content.userInfo["botId"] as? String else { return [] }
        if let entryId = content.userInfo["entryId"] as? String,
           await center.deliveredNotifications().contains(where: {
               $0.request.content.userInfo["entryId"] as? String == entryId && $0.request.content.userInfo["botId"] as? String == botId
           }) { return [] }
        return await MainActor.run {
            let accounts = AppStore.shared.accounts
            guard ctx == accounts.storage.id, let store = accounts.store(for: computerId), !store.isReading(botId) else { return [] }
            return [.banner, .list, .sound]
        }
    }
}

/// Keeps the Bots widget's snapshot current; asks WidgetKit to redraw only when
/// something the widget shows changes (who is working / needs you / unread).
@MainActor
enum BotsWidgetFeed {
    private struct Snapshot: Equatable {
        let computerId: ComputerID
        let id: String
        let name: String
        let shape: String
        let color: String
        let source: String
        let status: String
        let activity: String
        let message: String?
        let lastAt: Int64

        init(_ bot: Bot, computerId: ComputerID) {
            self.computerId = computerId
            id = bot.id; name = bot.name; shape = bot.avatarShape; color = bot.avatarColor; source = bot.avatarSource
            status = bot.status; activity = bot.activity; message = bot.lastMessage; lastAt = bot.lastAt
        }
    }
    private static var shown: [Snapshot]?
    private static var scope: String?

    static func reset() { shown = nil; scope = nil }

    static func update(_ roster: [RosterItem], storage: SharedStore.Context) {
        guard storage.id == SharedStore.activeContext.id else { return }
        storage.bots = roster.map { BotSnapshot(computerId: $0.ref.computerId, bot: $0.bot) }
        let currentScope = storage.id
        let signature = roster.filter { !$0.bot.hidden }.map { Snapshot($0.bot, computerId: $0.ref.computerId) }
        guard signature != shown || scope != currentScope else { return }
        shown = signature
        scope = currentScope
        WidgetCenter.shared.reloadTimelines(ofKind: "KithBots")
        WidgetCenter.shared.reloadTimelines(ofKind: "KithTeam")
        ControlCenter.shared.reloadControls(ofKind: "KithLeadBot")
    }
}
