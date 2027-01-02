import KithKit
import Foundation
import Observation

/// Opens the screen viewer, optionally watching a bot that's using the computer.
public struct ScreenRequest: Identifiable, Hashable, Sendable {
    public var watching: String?
    public var id: String { watching ?? "computer" }
    public init(watching: String? = nil) { self.watching = watching }
}

/// Where a message from this phone is: on its way, waiting in the relay mailbox for an offline
/// computer, accepted by the computer, or not sent.
public enum SendProgress: Sendable {
    case sending, queued, delivered, failed, cancelled
}

/// One computer's mirror (bots, transcripts) for a client (iPhone app, Mac window), kept by one
/// events stream (catch-up since `rev`, then live) over the encrypted channel.
/// `AccountStore` holds one per computer.
@MainActor
@Observable
public final class BotStore {
    public enum Connection: Equatable {
        case unpaired
        case connecting
        case online
        /// The relay says the computer isn't connected; messages can wait in its mailbox.
        case computerOffline(lastSeen: Date?)
        /// Can't reach the computer at all (no direct route, no relay).
        case offline(String)
        /// Revoked, lease expired, or the computer's identity changed.
        case unauthorized(String)
    }

    public private(set) var computer: Computer
    public internal(set) var connection: Connection = .connecting
    /// The first catch-up has arrived: everything up to the host's rev when this app connected.
    public internal(set) var caughtUp = false
    /// This connection's catch-up has arrived. Unlike `caughtUp`, false again as soon as the link goes, not at the next hello:
    /// until then the mirror is what the cache or the last connection held.
    var upToDate = false
    /// How often each of an invited person's rooms was read from the host (`loadRoom`): events never bring theirs.
    var roomReads: [String: Int] = [:]
    /// A thread's root message the chat scrolls to once it is on screen (the bot's page sends the owner to a conversation); the chat clears it.
    public var pendingThread: PendingThread?
    /// THE "jump to message" primitive: set this to open or scroll a chat to a message and flash it once. The open chat
    /// (a bot's, a group's, a topic's room) reads it; setting it while the chat is already open works too (a quote tap).
    /// It loads older pages when the message is not held (5 pages or 2 s), unfolds a topic holding it, and when the
    /// message is gone opens the chat at its end with `messageGone` raised. The chat clears it once landed.
    /// To open a chat that is not showing, also call `AppStore.openBot`.
    public var focusEntry: FocusEntry?
    /// Raised when a jump found nothing ("This message is no longer here"); the chat shows its capsule and lowers it.
    public var messageGone = false
    public struct FocusEntry: Equatable, Sendable {
        public var chat: String
        /// The message to land on. Nil: the agent's first message at or after `factAt` (a post with no entry).
        public var entry: String?
        /// The thread the message is in, so its replies can be fetched when the message is not held.
        public var thread: String?
        public var factAt: Date?
        public init(chat: String, entry: String?, thread: String? = nil, factAt: Date? = nil) {
            self.chat = chat
            self.entry = entry
            self.thread = thread
            self.factAt = factAt
        }
    }
    /// Asks for a jump to a Feed post's message: the entry, else its thread's root, else the agent's first message at
    /// or after `factAt`. Open the chat with `AppStore.openBot` too.
    public func jump(chat: String, entry: String?, thread: String? = nil, factAt: Date? = nil) {
        if entry == nil, let thread, factAt == nil {
            pendingThread = PendingThread(chat: chat, root: thread)
            focusEntry = nil
        } else {
            focusEntry = FocusEntry(chat: chat, entry: entry, thread: thread, factAt: factAt)
        }
    }
    /// Whether a chat can still be opened from here (a Feed post's source): false once the chat or room is gone.
    public func canOpen(chat: String) -> Bool {
        bots[chat] != nil || myRooms[chat] != nil || work.items[chat] != nil
    }
    /// Whether a Feed post's chat is a topic room (opened with `RoomScreen`) rather than an agent's chat or a group room
    /// (opened with `AppStore.openBot`). A bot or group id wins if both tables ever hold it.
    public func isTopicRoom(chat: String) -> Bool {
        FeedOpen.isTopicRoom(isBot: bots[chat] != nil, isGroupRoom: myRooms[chat] != nil, isTopic: work.items[chat] != nil)
    }
    var catchUpRev = Int64.max
    /// The `since` this connection's events stream was opened with; the `hello` that opens its
    /// catch-up reads it (after a mirror reset `rev` no longer says what was requested).
    var requestedSince: Int64 = 0
    /// Per bot, the lowest synced main-chat `seq` held when this connection's catch-up began
    /// (empty when it began from rev 0). See `isOutsideLoadedWindow`.
    var windowFloors: [String: Int64] = [:]
    static let dropGrace: Duration = .seconds(5)
    static let initialConnectionGrace: Duration = .seconds(1)
    /// Per store so tests can shrink or stretch the timers instead of racing wall-clock defaults.
    var dropGraceDuration = BotStore.dropGrace
    var initialGraceDuration = BotStore.initialConnectionGrace
    /// Seconds before the first retry of an events stream that ended; a test makes it long to look at the wait.
    var firstEventsRetry: Double = 1
    var actionPatienceDuration = BotStore.actionPatience
    var heldDrop: Connection?
    var dropTimer: Task<Void, Never>?
    /// How long an action waits for a reconnect before it gives up.
    static let actionPatience: Duration = .seconds(20)
    /// Actions waiting for the link to come back.
    var waiting = 0
    public internal(set) var hostRoute: HostRoute?
    public internal(set) var client: HostClient?
    /// Set on a computer this account joined by invite: shows the invite token on every connection that hasn't yet.
    @ObservationIgnored public var inviteTokens: (any InviteTokenStore)?
    /// Agents ringing the person right now (see `IncomingCalls`).
    public internal(set) var incomingCalls: [IncomingCall] = []
    /// Accepted calls already told to greet, so the agent speaks first only once.
    @ObservationIgnored var greeted: Set<String> = []
    public internal(set) var hello: Hello? {
        didSet { if let hello { knownMember = hello.grantedAgents != nil } }
    }
    /// What this phone last learned the account is on this computer (hello, the cloud's list, a kept invite, the cache);
    /// nil when nothing says. `isOwner` reads it only while there is no hello, so a guest is one before the Mac answers.
    public internal(set) var knownMember: Bool?
    /// Bots from outside (Grok and others) on this computer; see `BotGuestStore`.
    @ObservationIgnored public private(set) lazy var botGuests = BotGuestStore(store: self)
    /// "Use with" choices of Drive sheets closed while Google's page was open; see `OwnAccountKept`.
    @ObservationIgnored public let ownAccountKept = OwnAccountKept()
    /// The owner's Feed (see `FeedStore`), loaded when its screen appears. Never persisted.
    @ObservationIgnored public private(set) lazy var feed = FeedStore(host: { [weak self] in self?.client }, chats: { [weak self] in self.map { Array($0.bots.values) } ?? [] })
    /// The demos answer a room's reads themselves (and page it small), so nothing talks to a computer.
    @ObservationIgnored var roomHostOverride: (any TopicHost)?
    @ObservationIgnored var roomPageSize = RoomStore.pageSize
    /// The owner's Work (see `WorkStore`), loaded when its screen appears. Never persisted.
    @ObservationIgnored public private(set) lazy var work = WorkStore(host: { [weak self] in self?.client })
    /// An invited person's Work on this computer (`memberWork`), loaded when her Work appears. Never persisted.
    @ObservationIgnored public private(set) lazy var memberWork = MemberWorkStore(host: { [weak self] in self?.client })
    @ObservationIgnored public private(set) lazy var feedComposer = FeedComposer(
        host: { [weak self] in self?.client }, chats: { [weak self] in self.map { Array($0.bots.values) } ?? [] },
        startChat: { [weak self] agent in
            guard let self else { throw HostError.unreachable }
            return try await self.startChat(agent: agent)
        }, home: { [weak self] in self?.hello?.home ?? "main" })
    /// The host's version and protocol levels, kept even when the rest of its `hello` can't be read.
    public internal(set) var hostVersion: HostVersion?
    public internal(set) var bots: [String: Bot] = [:]
    /// Per chat, each its own observation scope (see `EntryShelf`); the shelf is not observed itself.
    @ObservationIgnored public let entries = EntryShelf()
    /// Where each thread works, by `threadFolderKey`; filled by `loadThread` and `setPlaceFolder`.
    public internal(set) var threadFolders: [String: PlaceFolder] = [:]
    /// The owner's projects as last listed, to tell a room whose project has no folder here; nil until loaded.
    public internal(set) var knownProjects: [HQProject]?
    @ObservationIgnored var loadingKnownProjects = false
    public internal(set) var usage: Usage
    /// The owner's last `hostHealth` answer and when it arrived (this phone's clock). Never persisted; a failed call keeps it.
    public internal(set) var machineHealth: HostContract.HostHealth?
    public internal(set) var machineHealthAt: Date?
    /// The computer's remote screen (`nil`: the host predates it).
    public internal(set) var screen: ScreenState?
    /// Members' new devices waiting for the owner's OK (see `decideAccessRequest`); always empty for a member.
    public internal(set) var accessRequests: [MemberAccessRequest] = []
    /// Installed on the computer, for the Plugins screen and bot settings.
    public internal(set) var installedConnectors: [InstalledConnector] = []
    public internal(set) var installedSkills: [InstalledSkill] = []
    /// The group rooms' conversations the host told this app about (turns, whose turn, how each ended).
    public internal(set) var roomConversations = RoomConversations()
    /// Bots whose older history has been fully paged in.
    public internal(set) var historyComplete: Set<String> = []
    /// Lost chats whose messages were dropped (see `applyAccess`).
    @ObservationIgnored var wipedChats: Set<String> = []
    var composerDrafts: [String: String] = [:]
    var sendingTopics: Set<String> = []
    /// The owner's view of each group room's people (stays, and the names behind them), read when a room opens. Kept with
    /// the mirror, so their faces show offline.
    public internal(set) var roomStays: [String: [RoomStay]] = [:]
    public internal(set) var roomPeopleEnabled: [String: Bool] = [:]
    public internal(set) var roomPeopleList: [HostPerson] = []
    /// The groups made with people while the app is open, and what is left to do for each.
    var newGroups: [String: NewGroupStore] = [:]
    /// The hash of the owner's own photo, from `people` (the owner's app only).
    var ownerPhoto: String?
    var ownerSky: Int?
    /// Which of the lists above, and `myRooms`, have answered in this connection, not from the mirror or the last one:
    /// `PhotoNotice` starts only on those.
    var liveRooms = false
    var livePeople = false
    var liveStays: Set<String> = []
    @ObservationIgnored var facePhotos: PersonPhotos?
    /// Counts `resync`s: the open chat reads its lines again on each, for names that changed (`rereadHistory`).
    public internal(set) var nameChanges = 0
    /// An invited person's rooms (`myRooms`): shown as groups, each with the stay its posts must carry.
    public internal(set) var myRooms: [String: HostContract.MyRoom] = [:]
    /// Mutes sent and not answered yet: a list read meanwhile keeps what the switch shows.
    @ObservationIgnored var pendingMutes: [String: Bool] = [:]
    @ObservationIgnored var roomsRefresh: Task<Void, Never>?
    /// Per store so a test need not wait out the pause.
    var roomsRefreshDelay: Duration = .seconds(1)
    /// The chat a tapped notification opened, until the room list says whether it is still the reader's.
    @ObservationIgnored var noticeWatch: (chat: String, gone: @MainActor () -> Void)?
    /// A room that went away under an open view (id to name): it shows the one neutral closed state.
    public internal(set) var closedRooms: [String: String] = [:]
    /// Her side of a group: the agents she added to a room (by grant name, kept for this launch: the host only lets her take
    /// back her own), the adds and removes on their way, and the questions that closed under her. Never persisted.
    public internal(set) var roomAgentsAdded: [String: Set<String>] = [:]
    public internal(set) var roomAgentsWorking: [String: Set<String>] = [:]
    public internal(set) var roomAsksClosed: Set<String> = []
    /// The names she asked the owner to let in, per room (normalized, kept for this launch): which pointers read "You asked".
    public internal(set) var roomInvitesAsked: [String: Set<String>] = [:]
    /// The owner's side: a room-invite card whose answer is on its way (one at a time), and the invite to share once it arrives.
    /// The link is a password: it lives here only until the share sheet closes, and is never logged or written down.
    public internal(set) var roomInviteAnswering: Set<String> = []
    public var roomInviteShare: RoomInviteShare?
    /// What was pasted into each draft, sent along so memory never takes it as the user's own words.
    @ObservationIgnored var composerPasted: [String: [String]] = [:]
    public var routineDrafts: [String: String] = [:]
    public let fileDownloads = FileDownloads()
    public var lastError: String?
    /// The message each chat is replying to: shown over the composer; the next send starts with its first line as a quote.
    var replyQuotes: [String: Entry] = [:]
    /// What the user picked per task on this device: open or folded in the main chat; nil follows the task.
    var taskChoices: [String: Bool] = [:]
    /// Stop calls on their way, so a second tap sends nothing.
    var stopping = InFlight()
    /// Held messages being sent again, by group: one call however many of its rows are tapped (`BotStore+HeldSend`).
    var retryingSends = InFlight()
    /// Where each chat's one box sends: the task a card's (or a message's) Reply picked, or a new task. Unset, it goes
    /// on with the task the host would (`Tasks.continuing`).
    var taskTargets: [String: TaskTarget] = [:]
    /// Where the chat's box sends now (nil for a chat without tasks).
    func destination(_ botId: String, now: Date = .now) -> TaskDestination? {
        guard let bot = bots[botId], bot.usesTasks else { return nil }
        return Tasks.destination(target: taskTargets[botId], bot: bot, chat: chat(botId), now: Int64(now.timeIntervalSince1970 * 1000))
    }
    /// Points the chat's box at the task an entry belongs to (a Reply); an entry outside any task changes nothing.
    func target(taskOf entry: Entry) {
        guard let task = Tasks.of(entry) else { return }
        taskTargets[entry.botId] = .task(task)
    }
    /// The open conversation (navigation path).
    public var selection: String?
    /// The remote screen viewer (iPhone); `kith://screen` opens it.
    public var screenRequest: ScreenRequest?

    // Platform hooks (push registration, Live Activities, widgets).
    /// Each time the channel becomes ready.
    public var onConnected: (@MainActor (BotStore) -> Void)?
    public var onBotUpdated: (@MainActor (Bot) -> Void)?
    public var onUsageChanged: (@MainActor (ComputerID, Usage) -> Void)?
    /// Every `call` event, so the system call UI can follow a call the host settles.
    public var onCallEvent: (@MainActor (IncomingCallEvent) -> Void)?
    /// A moment after each hello, with the ids of the calls the host repeated as ringing: the host sends nothing
    /// for a call that settled while the app was away, so the system call UI ends what is not in this set.
    public var onCallCatchUp: (@MainActor (Set<String>) -> Void)?
    /// Waits out the host's catch-up after a hello; a reconnect's hello starts it over.
    var catchUpTask: Task<Void, Never>?
    /// How long after a hello the host's repeated ringing calls are taken as complete. The catch-up follows the hello
    /// at once, and a quiet host sends no other event to mark its end, so a timer it is.
    static let catchUpWait: Duration = .seconds(3)
    /// Calls the system call UI is answering: the link stays up for them while the app is in the background.
    var callHolds: Set<String> = []
    /// A message to the bot from this phone moved along (the Live Activity follows it).
    public var onSent: (@MainActor (Bot, SendProgress) -> Void)?
    /// A bot appeared, changed or went away.
    var onRosterChanged: (@MainActor () -> Void)?
    /// The computer's addresses or keys changed (merged from its `hello`); persist it.
    var onComputerChanged: (@MainActor (Computer) -> Void)?

    public let storage: SharedStore.Context
    let makeTransport: @MainActor () async throws -> any HostTransport
    var transport: (any HostTransport)?
    var retired = false
    /// Files of messages not delivered yet (by client nonce), kept for a retry.
    @ObservationIgnored var outgoingFiles: [String: [OutgoingFile]] = [:]
    /// The folder chosen up front for messages not delivered yet (by client nonce), kept for a retry.
    @ObservationIgnored var outgoingStarts: [String: FolderChoice] = [:]

    var rev: Int64 = 0
    var hostId: String?
    var streamTask: Task<Void, Never>?
    var eventsTask: Task<Void, Never>?
    /// Events received and not applied yet (see `enqueue`), and the task that applies them.
    @ObservationIgnored var pendingEvents: [HostEvent] = []
    @ObservationIgnored var flushTask: Task<Void, Never>?
    /// Read receipts the batch being applied owes (see `noteVisibleConversations`).
    @ObservationIgnored var pendingAcks: Set<ReadingScope> = []
    /// Bumped by each restart of the events stream, so a batch stops at the event that restarted it.
    @ObservationIgnored var eventsGeneration = 0
    /// How long events gather before they are applied: during the catch-up, long enough that a few thousand events
    /// draw a handful of times; once caught up, short enough that a reply still streams in smoothly.
    static let catchUpBatchWait: Duration = .milliseconds(150)
    static let liveBatchWait: Duration = .milliseconds(30)
    var isActive = true
    struct VoiceCall {
        let botId: String
        let startRev: Int64
        let speak: @MainActor (String) -> Void
        /// A notice from the computer (approval needed), as opposed to the bot's reply.
        let announce: @MainActor (String) -> Void
        /// The growing text of a reply still being written, `final` once it's done. Set by an
        /// engine that speaks replies as they stream in; those get no `speak` call.
        var stream: (@MainActor (String, String, Bool) -> Void)?
        /// The bot started or stopped working.
        var working: (@MainActor (Bool) -> Void)?
        let end: @MainActor () -> Void
    }
    @ObservationIgnored var voiceCalls: [UUID: VoiceCall] = [:]
    var saveTask: Task<Void, Never>?
    var rewound = false
    /// Events stayed undecodable after the rewind.
    var unreadable = false
    /// While one side needs an update there's nothing to sync; `hello` is asked again this often.
    static let mismatchRecheck: Duration = .seconds(30)

    /// Permission cards whose answer is on its way, with the chosen option: the card shows
    /// a spinner on it and takes no second answer.
    public internal(set) var answering: [String: String] = [:]
    /// Per session, how a Stop of the old run holding it stands (cards of one session share it). Nothing while idle.
    public internal(set) var holderPhases: [String: HeldRunModel.Phase] = [:]
    /// Per approved card, the old run its owner stopped from it: the transcript's "Stopped the old … run" divider.
    public internal(set) var stoppedRuns: [String: StoppedRun] = [:]

    @ObservationIgnored var readingViews: [UUID: ReadingScope] = [:]

    var cacheStamp: String?
    /// False until the cached mirror has been read (and applied, when there is one): an empty roster before then is not an empty account.
    public internal(set) var cacheLoaded = false
    var cacheLoad: Task<Void, Never>?

    /// Loads this context's `DeviceIdentity` itself.
    public convenience init(computer: Computer, storage: SharedStore.Context) {
        self.init(computer: computer, storage: storage) {
            try await HostConnector.connect(computer, identity: try DeviceIdentity.load(context: storage))
        }
    }

    init(computer: Computer, storage: SharedStore.Context,
         transport: @escaping @MainActor () async throws -> any HostTransport) {
        self.computer = computer
        self.storage = storage
        makeTransport = transport
        usage = storage.usage[computer.id] ?? Usage()
        composerDrafts = storage.composerDrafts[computer.id] ?? [:]
        loadCache()
    }

    // MARK: derived

    /// Offline in any way: the computer is off, unreachable, or refuses this device.
    public var isOffline: Bool {
        switch connection {
        case .computerOffline, .offline, .unauthorized: true
        default: false
        }
    }

    /// Offline, but sends can wait in the relay mailbox until the computer is back.
    public var canQueue: Bool {
        // Only the warning is delayed; relay delivery can queue during that grace.
        if case .computerOffline = heldDrop ?? connection { computer.boxKey != nil && transport is any RemoteTransport } else { false }
    }

    /// What headers show: a reconnect the grace period keeps quiet reads "Connecting…"
    /// as soon as an action is waiting on it.
    public var shownConnection: Connection { waiting > 0 && connection == .online ? .connecting : connection }

    /// The name the account's cloud holds for this computer. It wins over the host's hello: a rename made from a phone
    /// lives in the cloud, and the host's own name would put the old one back on the next connect.
    public internal(set) var cloudName: String?

    public var hostName: String { cloudName ?? hello?.name ?? computer.name }

    /// Which side must update before this app and the host can work together
    /// (docs/reference/compatibility.md). `nil` until the host has answered, and whenever
    /// a version can't be read: an unknown is never a reason to lock someone out.
    public var mismatch: VersionMismatch? {
        guard let hostVersion else { return nil }
        if let found = VersionMismatch.check(hostVersion) { return found }
        // The host sends data this app can't read and speaks a newer protocol: this app is
        // behind, whatever the host's `minProtocol` says.
        if unreadable, (hostVersion.protocolLevel ?? 0) > VersionMismatch.protocolLevel {
            return .updateApp
        }
        return nil
    }

    /// Roster order: pinned first, then where the user dragged them, then most recent activity.
    public var roster: [Bot] {
        shownBots.filter { !$0.hidden }.sorted {
            if $0.pinned != $1.pinned { return $0.pinned }
            if $0.position != $1.position { return $0.position < $1.position }
            return $0.lastAt > $1.lastAt
        }
    }

    /// What this computer lets the person see: on one joined by invite, only the agents granted to them, whatever else
    /// the host sent (a taken-away agent leaves the list at once). An owner's hello has no list: all of it.
    var shownBots: [Bot] {
        guard let granted = hello?.grantedAgents else { return Array(bots.values) }
        let agents = Set(granted.map(\.agent))
        return bots.values.filter { myRooms[$0.id] != nil || ($0.hqAgent.map(agents.contains) ?? false) }
    }

    /// Cards outside this account's chats that wait for it on this computer (see `GuestPrompt`); `isOwner` is the
    /// account's role here.
    public func guestPrompts(isOwner: Bool) -> [GuestPrompt] { GuestPrompt.pending(in: entries.chats(excluding: Set(bots.keys)), known: Set(bots.keys), isOwner: isOwner) }

    /// Display name for a harness id, as the host reports it (falls back to the built-in list).
    public func backendName(_ id: String) -> String {
        hello?.backends.first { $0.id == id }?.name ?? BackendInfo.name(id)
    }

    public var hiddenBots: [Bot] { bots.values.filter(\.hidden).sorted { $0.name < $1.name } }

    /// A bot's or group's main chat (thread replies are left out).
    /// Rows the host marks `aside` belong in a room, not here, whether they came in history or as a live event.
    public func chat(_ botId: String) -> [Entry] { (entries[botId] ?? []).filter { $0.threadId == nil && $0.aside != true } }

    /// Everything in a chat, threads included (the full conversation), without what belongs in a room.
    public func allEntries(_ botId: String) -> [Entry] { (entries[botId] ?? []).filter { $0.aside != true } }

    /// The chat holds everything the host has now, rather than what was cached. Never so for an invited person's room: it is
    /// read on a timer, so only the next read (`roomReads`) says so.
    func isCurrent(_ botId: String) -> Bool {
        #if DEBUG
        // The screenshot demo has no computer to read from.
        if DemoScreens.active { return true }
        #endif
        return isOwner && upToDate
    }

    /// The chat's entries as the host sent them, rooms' rows included (a room reads its topic's from here too).
    public func allEntriesIncludingAside(_ botId: String) -> [Entry] { entries[botId] ?? [] }

    /// A catch-up full of thread replies can leave only a few main-chat entries, or none.
    public func canLoadOlder(_ botId: String) -> Bool {
        #if DEBUG
        // The screenshot demo has no computer to ask, so its "earlier messages" dot would pulse forever.
        if DemoScreens.active { return false }
        #endif
        return !historyComplete.contains(botId) && allEntries(botId).contains { $0.seq > 0 && $0.seq != Int64.max }
    }

    /// The replies in the thread on `root`, oldest first.
    public func replies(_ botId: String, root: String) -> [Entry] { (entries[botId] ?? []).filter { $0.threadId == root && $0.aside != true } }

    /// A group's bots that still exist.
    public func members(of group: Bot) -> [Bot] { group.members.compactMap { bots[$0] } }

    /// The outside bots a person brought into the group (the owner's own; they are members by id, with no roster row).
    public func guestMembers(of group: Bot) -> [BotGuest] {
        group.members.filter { bots[$0] == nil }.compactMap { botGuests.bot($0) }
    }

    /// Display name of an entry's author in a group chat.
    /// An invited person has no row for a room's agents: their name comes from `myRooms`.
    public func authorName(_ id: String?) -> String {
        id.flatMap { bots[$0]?.name ?? MemberRoomLogic.agentName(in: myRooms.values, id: $0) } ?? "A deleted bot"
    }

    func updateComputer(_ change: (inout Computer) -> Void) {
        var c = computer
        change(&c)
        guard c != computer else { return }
        computer = c
        onComputerChanged?(c)
    }
}

/// A file picked in the composer, sent with the next message.
public struct OutgoingFile: Identifiable, Sendable {
    /// Set again only for a file read back from `UnsentFiles`, which the saved entry names by this id.
    public internal(set) var id = UUID()
    public let name: String
    public let data: Data

    public init(name: String, data: Data) {
        self.name = name
        self.data = data
    }

    /// Anything larger is refused by the computer.
    public static let maxSize = 100 * 1024 * 1024
}

/// A thread to open in a chat: the root message of one conversation.
public struct PendingThread: Equatable, Sendable {
    public var chat: String
    public var root: String

    public init(chat: String, root: String) {
        self.chat = chat
        self.root = root
    }
}
