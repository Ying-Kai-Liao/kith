import KithKit
import KithUI
import SwiftUI
import UserNotifications
import WidgetKit

struct RootView: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(AccountSession.self) private var account
    @AppStorage("onboardingCompleted") private var onboardingCompleted = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// First launch only: past the welcome, on to setup.
    @State private var welcomed = false
    /// A call the person accepted, until its voice call ends.
    @State private var answered: AnsweredCall?
    /// Crew, Feed or Work: each keeps its own navigation stack.
    @State private var homeTab: HomeTab = {
        #if DEBUG
        if let name = DemoScreens.name, ["feed", "feed-page", "feed-page-noshot", "feed-page-failed", "feed-open-message", "feed-message-gone", "feed-open-room", "feed-link", "feed-blocks", "invitee-feed", "asks-feed", "asks-sheet", "asks-key", "asks-invite", "asks-answered", "asks-empty",
                                         "asks-invitee", "asks-key-keyboard"].contains(name) { return .feed }
        if ["work", "work-project", "work-project-search", "asks-work", "asks-empty-work", "work-bound", "work-release", "work-release-end",
                                         "invitee-work", "invitee-work-empty", "invitee-work-unreachable"].contains(DemoScreens.name ?? "") { return .work }
        #endif
        return .crew
    }()

    /// The open bot, as a NavigationStack path.
    private var path: Binding<[BotReference]> {
        Binding(get: { accounts.selection.map { [$0] } ?? [] }, set: { accounts.selection = $0.last })
    }

    var body: some View {
        Group {
            if !onboardingCompleted && accounts.computers.isEmpty && accounts.cloudComputers.isEmpty {
                if !welcomed && !account.isSignedIn && app.inviteJoin == nil {
                    WelcomeView { withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { welcomed = true } }
                        .transition(.move(edge: .leading).combined(with: .opacity))
                } else {
                    PairingView(onSkip: { onboardingCompleted = true }) {
                        if account.isSignedIn {
                            AccountSwitcherButton()
                        } else {
                            BackButton { withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { welcomed = false } }
                        }
                    }
                    .transition(.move(edge: .trailing).combined(with: .opacity))
                }
            } else {
                tabs
            }
        }
        .background(Palette.background)
        .onChange(of: accounts.computers.isEmpty && accounts.cloudComputers.isEmpty, initial: true) { _, empty in
            // Pairing, signing in to an account that has computers, or explicitly skipping completes
            // setup. Keep this device-level milestone across account changes and unpairing.
            if !empty { onboardingCompleted = true }
        }
        .kithDialog("Something went wrong", isPresented: errorShown, message: errorMessage, cancel: "OK", inPlace: true) { [] }
        .kithOverlay(isPresented: Binding(get: { screenTarget.wrappedValue != nil }, set: { if !$0 { screenTarget.wrappedValue = nil } })) { close in
            if let target = screenTarget.wrappedValue, let store = accounts.store(for: target.computerId) {
                ScreenView(watching: target.request.watching, close: close)
                    .environment(store)
                    .id(target.id)
            }
        }
        .onChange(of: app.answeredCall, initial: true) { _, call in
            if let call, let store = accounts.store(for: call.computerId) {
                answered = AnsweredCall(store: store, botId: call.botId, callId: call.callId, fromSystem: true, computerId: call.computerId)
            } else if call == nil, answered?.fromSystem == true {
                answered = nil
            }
        }
        .onChange(of: answered?.key) { old, new in
            // However the voice call ended, the system call ends with it.
            if new == nil, let old, let slash = old.firstIndex(of: "/") {
                app.answeredCallEnded(computerId: String(old[..<slash]), callId: String(old[old.index(after: slash)...]))
            }
        }
        .kithOverlay(isPresented: Binding(get: { ringing != nil || answered != nil }, set: { if !$0 { answered = nil } })) { close in
            if let answered {
                // The agent speaks first once the call is live.
                HomeCallCover(store: answered.store, botId: answered.botId, greet: answered.callId) { self.answered = nil; close() }
            } else if let (store, call) = ringing {
                IncomingCallView(call: call, bot: store.bots[call.botId]) {
                    Task {
                        if await store.acceptCall(call) {
                            answered = AnsweredCall(store: store, botId: call.botId, callId: call.id, computerId: store.computer.id)
                            store.dismissCall(call.id)
                        }
                    }
                } decline: {
                    store.declineCall(call)
                } reply: {
                    store.declineCall(call)
                    accounts.selection = BotReference(accountId: nil, computerId: store.computer.id, botId: call.botId)
                } snooze: {
                    store.declineCall(call)
                    snoozeCall(CallSnooze(ctx: accounts.storage.id, computerId: store.computer.id, botId: call.botId,
                                          name: store.bots[call.botId]?.name ?? call.name))
                }
                .id(call.id)
            }
        }
        .kithOverlay(isPresented: Binding(get: { app.callBack != nil }, set: { if !$0 { app.callBack = nil } })) { close in
            // A snoozed call ringing again: the agent's call, opened through the same cover as a call from Crew.
            if let ref = app.callBack, let store = accounts.store(for: ref.computerId) {
                HomeCallCover(store: store, botId: ref.botId) { app.callBack = nil; close() }
            }
        }
        .task {
            // A call whose ring is over drops out here too, even if the host's "missed" never reached this phone.
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                for computer in accounts.computers { accounts.store(for: computer.id)?.expireCalls() }
            }
        }
        .kithSheet(isPresented: Bindable(app).showComputers) {
            // Account holds Your devices: the profile menu's Computers, Crew's machine chips, Board waits and
            // kith://computers all land here. Holds the pushes inside the sheet; no bar shows.
            NavigationStack { AccountSwitcherView() }
        }
        .kithSheet(isPresented: Bindable(app).showSettings) {
            // Holds the pushes inside the sheet (Widgets & Live Activities); no bar shows.
            NavigationStack { SettingsView() }
        }
        .kithSheet(isPresented: Bindable(app).showUsage) { UsageSheet() }
        .kithSheet(item: roomInviteShare) { share in
            // The owner let a person into a group: the invite link to pass on, once. It is cleared when this closes.
            InviteLinkView(invite: share.invite, name: share.name, joins: "\(share.name) joins the group after accepting.")
            .background(Palette.background)
            .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Invite ready") }
        }
        .kithSheet(item: Binding(get: { app.guestPrompt.map(GuestPromptTarget.init) }, set: { app.guestPrompt = $0?.ref })) { target in
            let ref = target.ref
            if let store = accounts.store(for: ref.computerId) {
                GuestPromptSheet(store: store, chatId: ref.botId, isOwner: accounts.role(for: ref.computerId) == .owner,
                                 close: { app.guestPrompt = nil }, openChat: {
                    app.guestPrompt = nil
                    accounts.selection = ref
                })
            }
        }
        .kithSheet(item: Binding(get: { app.marketplace.map(MarketplaceTarget.init) }, set: { app.marketplace = $0?.computerId })) { target in
            // Switching computers inside keeps the sheet up and loads that computer's own marketplace.
            let computerId = app.marketplace ?? target.computerId
            if let store = accounts.store(for: computerId) {
                MarketplaceView(computers: accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }
                                    .filter { $0.connection == .online }
                                    .map { ($0.computer.id, $0.hostName) },
                                computer: Binding(get: { computerId }, set: { app.marketplace = $0 }))
                    .environment(store)
                    .id(computerId)
            }
        }
    }

    /// Home is three places, each with its own stack: Crew, with a chat pushed over it, Feed and Work. Usage, Extensions,
    /// Computers and Settings are sheets from the profile menu; opening a bot (notification, widget, link) pushes its chat.
    private var tabs: some View {
        ZStack {
            NavigationStack(path: path) {
                BotListView(tab: $homeTab)
                    .navigationDestination(for: BotReference.self) { ref in
                        if let contactId = PersonChatRoute.contactId(of: ref) {
                            PersonChatScreen(contactId: contactId)
                        } else {
                            ChatScreen(ref: ref)
                        }
                    }
            }
            .personChats(app.personChats)
            .tint(Palette.text)
            .opacity(homeTab == .crew ? 1 : 0)
            .allowsHitTesting(homeTab == .crew)
            .accessibilityHidden(homeTab != .crew)
            if homeTab == .feed { HomeFeedStack(tab: $homeTab) }
            if homeTab == .work { HomeWorkStack(tab: $homeTab) }
        }
        // A chat opened from a notification, widget or link is in Crew.
        .onChange(of: accounts.selection) { _, new in if new != nil { homeTab = .crew } }
        // The You page's People card: back to the Chat list from any tab or open chat.
        .onChange(of: app.showPeopleChat) { _, on in
            guard on else { return }
            homeTab = .crew
            accounts.selection = nil
        }
    }

    // MARK: incoming calls

    private struct AnsweredCall {
        let store: BotStore
        let botId: String
        let callId: String
        /// Answered in the system call UI, which can also hang it up.
        var fromSystem = false
        var key: String { CallPush.key(computerId: computerId, callId: callId) }
        let computerId: ComputerID
    }

    /// "In 10 min": a local notification that rings this agent's call again. One pending per agent.
    private func snoozeCall(_ snooze: CallSnooze) {
        let content = UNMutableNotificationContent()
        content.title = snooze.title
        content.body = snooze.body
        content.sound = .default
        content.categoryIdentifier = CallSnooze.category
        content.userInfo = snooze.userInfo
        let request = UNNotificationRequest(identifier: snooze.identifier, content: content,
                                            trigger: UNTimeIntervalNotificationTrigger(timeInterval: CallSnooze.delay, repeats: false))
        // Same identifier replaces the pending one.
        UNUserNotificationCenter.current().add(request)
    }

    /// The first agent ringing on any computer.
    private var ringing: (BotStore, IncomingCall)? {
        for computer in accounts.computers {
            // A call the system call UI is already ringing is not shown twice.
            if let store = accounts.store(for: computer.id),
               let call = store.incomingCalls.first(where: { !CallCoordinator.shared.owned.owns(computerId: computer.id, callId: $0.id) }) {
                return (store, call)
            }
        }
        return nil
    }

    // MARK: one place for every computer's errors and screen requests

    private var errorMessage: String? {
        accounts.lastError ?? accounts.computers.lazy.compactMap { accounts.store(for: $0.id)?.lastError }.first
    }

    /// The invite a "Let <name> in" answer returned, from whichever computer's card was answered.
    private var roomInviteShare: Binding<RoomInviteShare?> {
        Binding(get: { accounts.computers.lazy.compactMap { accounts.store(for: $0.id)?.roomInviteShare }.first }, set: { share in
            guard share == nil else { return }
            for computer in accounts.computers { accounts.store(for: computer.id)?.roomInviteShare = nil }
        })
    }

    private var errorShown: Binding<Bool> {
        Binding(get: { errorMessage != nil }, set: { shown in
            guard !shown else { return }
            accounts.lastError = nil
            for computer in accounts.computers { accounts.store(for: computer.id)?.lastError = nil }
        })
    }

    private struct ScreenTarget: Identifiable {
        let computerId: ComputerID
        let request: ScreenRequest
        var id: String { "\(computerId)/\(request.id)" }
    }

    /// Any computer's "open the screen" request (thread toolbar, computers list, `kith://screen`).
    private var screenTarget: Binding<ScreenTarget?> {
        Binding(get: {
            accounts.computers.lazy.compactMap { c in
                accounts.store(for: c.id)?.screenRequest.map { ScreenTarget(computerId: c.id, request: $0) }
            }.first
        }, set: { target in
            guard target == nil else { return }
            for computer in accounts.computers { accounts.store(for: computer.id)?.screenRequest = nil }
        })
    }
}

private struct GuestPromptTarget: Identifiable {
    let ref: BotReference
    var id: BotReference { ref }
}

/// A conversation, talking to the computer the bot lives on.
private struct ChatScreen: View {
    let ref: BotReference
    @Environment(AccountStore.self) private var accounts
    @State private var sharing = DemoScreens.open("SHARE") != nil

    var body: some View {
        if let store = accounts.store(for: ref.computerId) {
            ThreadView(botId: ref.botId, onShare: canShare(store) ? { sharing = true } : nil)
                .environment(store)
                .kithSheet(isPresented: $sharing) {
                    if let bot = store.bots[ref.botId], let agent = bot.hqAgent {
                        ShareAgentSheet(store: store, agent: agent, name: bot.name)
                    }
                }
        } else {
            VStack(spacing: 0) {
                ScreenHeader { BackButton { accounts.selection = nil } } title: { EmptyView() } trailing: { EmptyView() }
                EmptyState(title: "This computer was removed", systemImage: "desktopcomputer.trianglebadge.exclamationmark")
            }
            .background(Palette.background)
            .hidesSystemNavigationBar()
        }
    }

    /// Share is the owner's, on a connected computer, for one agent (not a group chat).
    private func canShare(_ store: BotStore) -> Bool {
        guard accounts.role(for: ref.computerId) == .owner, store.connection == .online,
              let bot = store.bots[ref.botId], !bot.isGroup else { return false }
        return AgentShare.canShare(hqAgent: bot.hqAgent)
    }
}

/// Where your bots show up outside the app: Widget, Live Activity and Dynamic Island,
/// each designed and switched on here. Settings > Widgets & Live Activities.
struct WidgetsAndActivitiesView: View {
    enum Surface: Hashable { case widget, liveActivity, island }

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    // Screenshots: KITH_STATE_SURFACE=widget|liveActivity|island opens it on that gallery.
    @State private var surface: Surface = {
        #if DEBUG
            switch ProcessInfo.processInfo.environment["KITH_STATE_SURFACE"] {
            case "liveActivity": return .liveActivity
            case "island": return .island
            default: return .widget
            }
        #else
            return .widget
        #endif
    }()

    var body: some View {
        VStack(spacing: 0) {
            SegmentedChoice(selection: $surface, options: [
                (.widget, "Widget"), (.liveActivity, "Live Activity"), (.island, "Dynamic Island"),
            ])
            .padding(.horizontal, 16)
            .padding(.bottom, 8)
            ZStack {
                // Holds the gallery's pushes (Lock Screen widgets); no bar shows.
                NavigationStack { WidgetGalleryView() }
                    .environment(\.stateSurfaceActive, surface == .widget)
                    .tabLayer(surface == .widget)
                ActivityGalleryView(forms: [.lockScreen])
                    .tabLayer(surface == .liveActivity)
                ActivityGalleryView(forms: [.compact, .minimal, .expanded])
                    .tabLayer(surface == .island)
            }
            .animation(Motion.reduced(Motion.fade, reduceMotion), value: surface)
        }
        .page("Widgets & Live Activities", pushed: true)
    }
}

/// Usage for one computer at a time: the last active one, which the Usage widget shows too.
private struct UsageSheet: View {
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    /// Picked here; also becomes the computer the Usage widget shows.
    @State private var picked: ComputerID?

    var body: some View {
        let store = picked.flatMap(accounts.store(for:)) ?? app.currentStore
        VStack(spacing: 0) {
            ScreenHeader {
                EmptyView()
            } title: {
                Text("Usage").font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            } trailing: {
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
                DonePill()
            }
            if let store {
                UsageView()
                    .environment(store)
                    .id(store.computer.id)
            } else {
                EmptyState(title: "No computer yet", systemImage: "chart.bar",
                           message: "Usage shows up once a computer is connected.")
            }
        }
        .background(Palette.background)
    }
}

/// A centered icon, title and optional line: what a screen shows when it has nothing yet.
struct EmptyState: View {
    let title: String
    let systemImage: String
    var message: String?

    var body: some View {
        VStack(spacing: 8) {
            Image(systemName: systemImage).font(.system(size: 40)).foregroundStyle(Palette.tertiary)
            Text(title).font(.title3.weight(.semibold)).foregroundStyle(Palette.text)
            if let message {
                Text(message).font(.subheadline).foregroundStyle(Palette.secondary)
            }
        }
        .multilineTextAlignment(.center)
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// A page's title row inside a modal: the close button on the modal's first page,
/// a back button once pushed inside it.
struct PageHeader<Trailing: View>: View {
    let title: String
    var pushed = false
    let trailing: Trailing
    @Environment(\.dismiss) private var pop

    init(_ title: String, pushed: Bool = false, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.pushed = pushed
        self.trailing = trailing()
    }

    var body: some View {
        if pushed {
            ScreenHeader {
                BackButton { pop() }
            } title: {
                Text(title).font(.body.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
            } trailing: {
                trailing
            }
        } else {
            ScreenHeader {
                EmptyView()
            } title: {
                Text(title).font(.body.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
            } trailing: {
                trailing
                DonePill()
            }
        }
    }
}

/// The glass "Done" pill that closes a sheet from its title bar.
struct DonePill: View {
    @Environment(\.dismissModal) private var dismiss

    var body: some View {
        Button { dismiss() } label: {
            Text("Done").font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
                .padding(.horizontal, 14).frame(height: 32)
                .kithGlass(in: Capsule(), interactive: true)
        }
        .buttonStyle(.plain)
        .keyboardShortcut(.cancelAction)
        .accessibilityLabel("Done")
    }
}

extension PageHeader where Trailing == EmptyView {
    init(_ title: String, pushed: Bool = false) { self.init(title, pushed: pushed) { EmptyView() } }
}

extension View {
    /// Tops a screen with its `PageHeader` in place of the system navigation bar.
    func page(_ title: String, pushed: Bool = false) -> some View {
        VStack(spacing: 0) {
            PageHeader(title, pushed: pushed)
            self
        }
        .background(Palette.background)
        .hidesSystemNavigationBar()
    }
}

private extension View {
    /// One tab's stack in the root ZStack: visible and interactive only while selected.
    func tabLayer(_ selected: Bool) -> some View {
        opacity(selected ? 1 : 0)
            .allowsHitTesting(selected)
            .accessibilityHidden(!selected)
    }
}

/// Account computers this iPhone asked on its own after sign-in: the code to check, until they answer.
struct AccessBanners: View {
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        VStack(spacing: 8) {
            // The code to compare on the computer. A first-time invitee's device is let in by itself (the token proves it), but
            // a member's new device has no token: the owner compares its code, so it shows too.
            ForEach(Array(accounts.pendingAccess.values).sorted { $0.requestId < $1.requestId }) { ticket in
                let name = accounts.cloudComputers.first { $0.computerId == ticket.computerId }?.name ?? "Your computer"
                let member = accounts.role(for: ticket.computerId) == .member
                HStack(spacing: 12) {
                    Spinner(size: 16)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(member ? "Asking \(name) for access" : "Approve on \(name)")
                            .font(.subheadline.weight(.medium)).foregroundStyle(Palette.text)
                        Text(member ? InviteJoin.codeLine(ticket.code) : "Code \(ticket.code.prefix(3)) \(ticket.code.suffix(3))")
                            .font(.footnote.monospacedDigit()).foregroundStyle(Palette.secondary)
                    }
                    Spacer(minLength: 8)
                    IconButton("Cancel request", systemImage: "xmark") {
                        Task { await accounts.cancelAccess(ticket.computerId) }
                    }
                }
                .padding(.leading, 14)
                .padding(.trailing, 6)
                .padding(.vertical, 8)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .padding(.horizontal, 16)
        .padding(.bottom, accounts.pendingAccess.isEmpty ? 0 : 8)
        .animation(Motion.layout, value: accounts.pendingAccess.keys.sorted())
        .accessibilityElement(children: .contain)
    }
}

/// The marketplace sheet's item, so it keeps its computer while sliding away.
private struct MarketplaceTarget: Identifiable {
    let computerId: ComputerID
    var id: String { "marketplace" }
}
