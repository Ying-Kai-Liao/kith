import KithKit
import KithUI
import PhotosUI
import SwiftUI

/// The top bar of both places, as the mock's tabTop(): your picture (the profile menu) on the left, the Crew | Feed | Work
/// switch in the middle, and whatever the place needs on the right.
struct HomeTopBar<Trailing: View>: View {
    @Binding var tab: HomeTab
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack {
            ProfileMenu()
            Spacer(minLength: 8)
            HomeTabSwitch(selection: $tab)
            Spacer(minLength: 8)
            trailing
        }
        .padding(.horizontal, KithSpacing.gutter)
        .padding(.top, 4)
    }
}

/// A topic room opened from a Feed post.
private struct FeedTopicRoom: Hashable {
    var computerId: ComputerID
    var topicId: String
}

/// The Feed place: its own navigation stack under the shared sky and top bar, showing the owner's Feed.
struct HomeFeedStack: View {
    @Binding var tab: HomeTab
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    // The box's + and call, staged the way Crew's dock stages them.
    @State private var files: [OutgoingFile] = []
    @State private var pickingPhotos = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var pickingFiles = false
    @State private var pickingCamera = false
    @State private var picking: AgentPick?
    @State private var calling: BotListView.CallTarget?
    @State private var topicRoom: FeedTopicRoom?

    /// The feed is the owner's: the first computer you own.
    private var feedStore: BotStore? {
        accounts.computers.lazy.compactMap { accounts.store(for: $0.id) }.first { $0.isOwner }
    }

    /// Every computer you own: the "your turn" cards come from all of them.
    private var ownedStores: [BotStore] {
        accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }
    }

    /// Every computer this account was invited to: their `memberFeed` posts and asks join the Feed.
    private var memberStores: [BotStore] {
        accounts.computers.filter { accounts.role(for: $0.id) == .member }.compactMap { accounts.store(for: $0.id) }
    }

    /// The owner of an invited-to computer, as the shared agents' rows name them.
    private func ownerName(_ store: BotStore) -> String {
        let inviter = chats?.ready == true ? chats?.contacts.first { $0.role == .invitee }.map { PersonChatNames.display($0) } : nil
        return InviteeCrew.owner(roomOwner: store.myRooms.values.compactMap(\.ownerName).first, inviter: inviter, computerName: store.hostName)
    }

    private static var isDemo: Bool {
        #if DEBUG
        DemoScreens.name.map { ["feed", "feed-page", "feed-page-noshot", "feed-page-failed", "feed-open-message", "feed-message-gone", "feed-open-room", "feed-link", "feed-blocks", "asks-feed", "asks-sheet", "asks-key", "asks-invite", "asks-answered", "asks-empty", "asks-key-keyboard"].contains($0) } == true
        #else
        false
        #endif
    }

    /// Opens a chat the way Crew does: through `AppStore.openBot`, landing on the entry when given.
    /// A Feed post's `thread` and `factAt` come along when the card passes them (see `BotStore.jump`).
    private func openChat(_ store: BotStore, chat: String, entry: String?, thread: String? = nil, factAt: Date? = nil) {
        store.jump(chat: chat, entry: entry, thread: thread, factAt: factAt)
        // A post from a topic room opens that room, pushed from the Feed; RoomView lands on the jump itself.
        if store.isTopicRoom(chat: chat) {
            topicRoom = FeedTopicRoom(computerId: store.computer.id, topicId: chat)
            return
        }
        app.openBot(BotReference(accountId: accounts.accountId, computerId: store.computer.id, botId: chat))
    }

    var body: some View {
        NavigationStack {
            ZStack(alignment: .top) {
                SkyBackground(.home)
                if Self.isDemo {
                    #if DEBUG
                    FeedDemoScreen()
                    #endif
                } else if feedStore != nil || !memberStores.isEmpty {
                    let members = memberStores.map { FeedMemberSource(store: $0, owner: ownerName($0)) }
                    let openAsk: (ComputerID, String, String?) -> Void = { computer, chat, entry in
                        if let asking = accounts.store(for: computer) { openChat(asking, chat: chat, entry: entry) }
                    }
                    if let store = feedStore {
                        FeedView(store: store, stores: ownedStores, members: members, attach: attach(store),
                                 memberAsks: memberStores.map { FeedAskSource(store: $0) }, onOpenAsk: openAsk) { chat, entry, thread, factAt in
                            openChat(store, chat: chat, entry: entry, thread: thread, factAt: factAt)
                        }
                        .id(store.computer.id)
                    } else {
                        // Invited only: no owner Feed, no box. Her posts are the chats she is in; nothing opens from a ring.
                        FeedView(store: nil, stores: [], members: members, memberAsks: memberStores.map { FeedAskSource(store: $0) },
                                 onOpenAsk: openAsk) { _, _, _, _ in }
                    }
                } else {
                    Text("Connect a computer to see the Feed.").foregroundStyle(Palette.secondary)
                }
            }
            .safeAreaInset(edge: .top, spacing: 0) {
                // The same width as Crew's new-chat button, so the switch sits where it does there.
                HomeTopBar(tab: $tab) { Color.clear.frame(width: 44, height: 44) }
            }
            .toolbar(.hidden, for: .navigationBar)
            .navigationDestination(item: $topicRoom) { room in
                if let store = accounts.store(for: room.computerId) { RoomScreen(store: store, topicId: room.topicId) }
            }
        }
        .tint(Palette.text)
        .modifier(feedSheets)
    }

    // MARK: the box's + and call, as Crew's

    private func attach(_ store: BotStore) -> FeedAttach {
        FeedAttach(
            hasFiles: !files.isEmpty,
            strip: AnyView(HomeAttachmentChips(files: files) { file in
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { files.removeAll { $0.id == file.id } }
            }),
            onCall: { call(store) },
            onPhotos: { pickingPhotos = true },
            onCamera: { if CameraPicker.isAvailable { pickingCamera = true } else { accounts.lastError = "This device has no camera." } },
            onFiles: { pickingFiles = true },
            onSent: { chat in
                // The text went to this chat; the staged files follow it there.
                guard !files.isEmpty else { return }
                store.send("", to: chat, files: files)
                files = []
            })
    }

    private func agents(_ store: BotStore) -> [RosterItem] {
        accounts.roster.filter { $0.ref.computerId == store.computer.id && !$0.bot.isGroup }
    }

    /// One agent is called straight away; with several, the person picks.
    private func call(_ store: BotStore) {
        guard calling == nil, picking == nil else { return }
        let all = agents(store)
        if all.count == 1, let only = all.first { startCall(store, only.bot.id) } else { picking = .call }
    }

    private func startCall(_ store: BotStore, _ botId: String) {
        if let block = HomeCallCover.block(store: store, botId: botId) {
            store.lastError = block
        } else {
            calling = BotListView.CallTarget(store: store, botId: botId)
        }
    }

    private var feedSheets: FeedSheets {
        FeedSheets(
            picking: $picking, calling: $calling, pickingPhotos: $pickingPhotos, photoItems: $photoItems,
            pickingFiles: $pickingFiles, pickingCamera: $pickingCamera,
            choices: {
                guard let store = feedStore else { return [] }
                return agents(store).map { item in
                    PickAgentSheet.Choice(model: CrewRows.model(for: item, store: store, team: false)) { startCall(store, item.bot.id) }
                }
            },
            addPhotos: { items in
                Task {
                    var images: [Data] = []
                    for item in items { if let data = try? await item.loadTransferable(type: Data.self) { images.append(data) } }
                    append(HomeAttachments.photos(images))
                }
            },
            addFiles: { append(HomeAttachments.files(from: $0)) },
            addCamera: { append(HomeAttachments.photos([$0])) })
    }

    private func append(_ new: [OutgoingFile]) {
        let result = HomeAttachments.accepted(new)
        if let error = result.error { accounts.lastError = error }
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { files += result.files }
    }
}

/// The Feed's pickers and call cover, the same ones Crew's dock raises.
private struct FeedSheets: ViewModifier {
    @Environment(AccountStore.self) private var accounts
    @Binding var picking: AgentPick?
    @Binding var calling: BotListView.CallTarget?
    @Binding var pickingPhotos: Bool
    @Binding var photoItems: [PhotosPickerItem]
    @Binding var pickingFiles: Bool
    @Binding var pickingCamera: Bool
    let choices: () -> [PickAgentSheet.Choice]
    let addPhotos: ([PhotosPickerItem]) -> Void
    let addFiles: ([URL]) -> Void
    let addCamera: (Data) -> Void

    func body(content: Content) -> some View {
        content
            .kithSheet(item: $picking) { pick in PickAgentSheet(title: pick.title, choices: choices()) }
            .fullScreenCover(item: $calling) { target in
                HomeCallCover(store: target.store, botId: target.botId) { calling = nil }
            }
            .photosPicker(isPresented: $pickingPhotos, selection: $photoItems, maxSelectionCount: 10, matching: .images)
            .onChange(of: photoItems) { _, items in
                guard !items.isEmpty else { return }
                photoItems = []
                addPhotos(items)
            }
            // Only one file importer may be presented in the stack: while a chat is pushed, its composer's must be it.
            .background {
                if accounts.selection == nil {
                    Color.clear.fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                        if case .success(let urls) = result { addFiles(urls) }
                    }
                }
            }
            .fullScreenCover(isPresented: $pickingCamera) { CameraPicker(picked: addCamera).ignoresSafeArea() }
    }
}

#if DEBUG
/// `-kithDemoScreens feed`: the Feed over invented posts.
private struct FeedDemoScreen: View {
    @State private var parts = FeedDemo.make()
    var body: some View { FeedView(feed: parts.feed, composer: parts.composer, asks: [parts.asks]) { _, _, _, _ in } }
}
#endif

/// The Work place: its own navigation stack under the shared sky and top bar, showing what moves on every computer you own.
struct HomeWorkStack: View {
    @Binding var tab: HomeTab
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(PersonChatStore.self) private var chats: PersonChatStore?

    private var ownedStores: [BotStore] {
        accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }
    }

    /// Computers she joined by an invite: their `memberWork` is her Work there.
    private var memberStores: [BotStore] {
        accounts.computers.filter { accounts.role(for: $0.id) == .member }.compactMap { accounts.store(for: $0.id) }
    }

    /// The owner of a joined computer, as the shared agents' rows name them.
    private func ownerName(_ store: BotStore) -> String {
        let inviter = chats?.ready == true ? chats?.contacts.first { $0.role == .invitee }.map { PersonChatNames.display($0) } : nil
        return InviteeCrew.owner(roomOwner: store.myRooms.values.compactMap(\.ownerName).first, inviter: inviter, computerName: store.hostName)
    }

    /// A row opens its source: the room, or her person chat with the owner.
    private func openMemberWork(_ store: BotStore, _ source: HostContract.MemberWorkOpen, _ lastLineId: String?) {
        if source.kind == "room" {
            // The newest line she is shown: scrolled to when it is loaded, else the room opens at the bottom as before.
            store.focusEntry = lastLineId.flatMap { id in store.chat(source.id).contains { $0.id == id } ? BotStore.FocusEntry(chat: source.id, entry: id) : nil }
            app.openBot(BotReference(accountId: accounts.accountId, computerId: store.computer.id, botId: source.id))
        } else if let contact = chats?.contacts.first(where: { $0.role == .invitee }) {
            chats?.focus = lastLineId
            accounts.selection = PersonChatRoute.ref(contact.contactId)
        }
    }

    private static var isDemo: Bool {
        #if DEBUG
        DemoScreens.name.map { ["work", "work-project", "asks-work", "asks-empty-work", "work-bound", "work-release", "work-release-end", "work-project-search"].contains($0) } == true
        #else
        false
        #endif
    }

    /// The pushed pages: `-kithDemoScreens work-project` starts on a project's page.
    @State private var path = NavigationPath()

    var body: some View {
        NavigationStack(path: $path) {
            ZStack(alignment: .top) {
                SkyBackground(.home)
                if Self.isDemo {
                    #if DEBUG
                    WorkDemoScreen()
                    #endif
                } else if ownedStores.isEmpty, !memberStores.isEmpty {
                    MemberWorkView(stores: memberStores, owner: ownerName, onOpen: openMemberWork)
                } else {
                    WorkView(stores: ownedStores, joined: memberStores.isEmpty ? nil : JoinedWork(stores: memberStores, owner: ownerName, onOpen: openMemberWork)) { computer, chat in
                        app.openBot(BotReference(accountId: accounts.accountId, computerId: computer, botId: chat))
                    }
                }
            }
            .safeAreaInset(edge: .top, spacing: 0) {
                HomeTopBar(tab: $tab) { Color.clear.frame(width: 44, height: 44) }
            }
            .toolbar(.hidden, for: .navigationBar)
        }
        .tint(Palette.text)
        #if DEBUG
        .task {
            if DemoScreens.name == "work-project" || DemoScreens.name == "work-project-search" { path.append(WorkProjectRoute(projectId: "harbour")) }
            if DemoScreens.name == "work-release" || DemoScreens.name == "work-release-end" { path.append(WorkProjectRoute(projectId: "kith")) }
        }
        #endif
    }
}

#if DEBUG
/// `-kithDemoScreens work`: Work over invented items; `work-bound` and `work-release` put Kith on the Release kind.
private struct WorkDemoScreen: View {
    @State private var source = (DemoScreens.name.map { ["work-bound", "work-release", "work-release-end", "work-project-search"].contains($0) } == true) ? ProjectPageDemo.make() : WorkDemo.make()
    var body: some View { WorkView(sources: [source]) }
}
#endif
