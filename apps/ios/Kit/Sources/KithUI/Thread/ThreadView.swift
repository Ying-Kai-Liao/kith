import KithKit
import SwiftUI
import UIKit

/// One endless, flat conversation with a bot or a group chat: messages and the replies of every task, in time order.
/// An agent's working steps (tool calls, thinking) never show. Any message can be replied to (a quote over the composer).
public struct ThreadView: View {
    let botId: String

    /// Set where the owner may share this agent (the header then shows Share); the app presents the sheet.
    let onShare: (() -> Void)?

    public init(botId: String, onShare: (() -> Void)? = nil) {
        self.botId = botId
        self.onShare = onShare
    }
    @Environment(BotStore.self) var model
    @Environment(\.dismiss) var dismiss
    /// Topic cards opened inline, by card id. Not persisted: a topic starts folded.
    @State var expandedTopics: Set<String> = []
    /// The topic room being read, opened from a divider in the chat.
    @State var room: RoomRoute?
    /// The topic whose title is being asked for or changed.
    @State var titling: TopicTitling?
    @State var botChat: BotChatTarget?
    @State var editingGroup = false
    @State var roomInfo = false
    @State var addToGroup = false
    @State var details: DetailsRequest?
    @State var confirmNewSession = false
    @State var confirmDelete: Bot?
    @State var confirmLeave = false
    @State var calling = false
    /// The chat stays on the newest message until the reader scrolls away.
    @State var following = true
    /// The reply whose time and context line is showing; scrolling closes it.
    @State var contextLineEntry: String?
    @State var loadingEarlier = false
    /// Gist or Full for the whole chat, remembered app-wide: gist folds every long agent reply to its first sentence.
    @AppStorage(GistSetting.key) var gistMode = GistSetting.defaultMode
    /// Replies opened on their own while the chat is in Gist mode (or closed again after Full). Cleared when the mode changes.
    @State var gistOpened: Set<String> = []
    /// Counts the changes that resize rows in place; the list keeps the reader's place across each.
    @State var foldEpoch = 0
    @Environment(\.accessibilityReduceMotion) var reduceMotion
    /// The group room's "Catch me up" line: its read point and what it wrote, until the room is left.
    @State var catchUp = CatchUpSession()
    /// The group's "Everyone in your groups now sees your photo" line, until the chat is left.
    @State var photoNotice = PhotoNoticeSession()
    @State var changingPhoto = false
    @Environment(\.profilePhotoChange) var profilePhoto

    var bot: Bot? { model.bots[botId] }


    /// The messages (each platform's own `transcript`, in its `ThreadView+` file) and the
    /// composer, without the platform's top chrome.
    private var chat: some View {
        transcript
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 6) {
                // Rooms with people: that no agent answers, and why. Fix opens Room info (owner only).
                if let bot, bot.isGroup { WontAnswerLine(group: bot) { roomInfo = true }.padding(.horizontal, 16) }
                if let bot, let made = model.newGroups[bot.id] { NewGroupCard(group: bot, made: made).padding(.horizontal, 16) }
                // A bot's tasks carry their own writer banner on the card, so the box stays (a send to a held task
                // takes it over first, or waits for the terminal); elsewhere the banner sits over the box.
                switch ThreadFeed.chatBottom(held: bot?.usesTasks == true && bot?.botGuest == nil ? nil : ThreadFeed.heldTask(in: model.chat(botId)),
                                             mismatch: model.mismatch != nil, guest: bot?.botGuest != nil, flagged: bot?.isFlagged == true) {
                case .updateNeeded:
                    // Nothing sent now could be read on the other side.
                    if let mismatch = model.mismatch {
                        UpdateNeededCard(store: model, mismatch: mismatch)
                            .padding(.horizontal, 16)
                            .padding(.bottom, 8)
                            .transition(.opacity)
                    }
                case .writerBanner(let rootId):
                    ThreadWriterDock(botId: botId, rootId: rootId)
                case .writerBannerAndComposer(let rootId):
                    // A terminal holds the thread the box goes on with: a message waits until it lets go (the host
                    // queues it), and the box's New task still starts another.
                    ThreadWriterDock(botId: botId, rootId: rootId)
                    Composer(botId: botId)
                case .readOnly:
                    // A bot from outside's conversation: the owner reads along, nothing is sent here.
                    if let guest = bot?.botGuest { ReadOnlyLine(text: guest.readOnlyLine) }
                case .flagged:
                    if let bot { NativeBotNotice(bot: bot) }
                case .composer:
                    // The phone is in the top bar, so the dock has no call button.
                    Composer(botId: botId)
                }
            }
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: model.mismatch)
            // The glass box is clear: scrolled text read through it as a ghost. Blur what passes under the whole
            // bottom area (pills and box), fading out upward so the transcript doesn't end in a hard edge.
            .background(alignment: .bottom) {
                Rectangle().fill(.ultraThinMaterial)
                    .mask(LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: UnitPoint(x: 0.5, y: 0.35)))
                    .padding(.top, -24)
                    .ignoresSafeArea(edges: .bottom)
                    .allowsHitTesting(false)
            }
        }
        // The call takes the whole screen; ending it, or leaving this chat, comes back here.
        .fullScreenCover(isPresented: $calling) {
            CallScreen(botId: botId) { calling = false }
        }
    }

    /// Why a call can't start now; nil when it can. The phone and header buttons show it.
    var callBlock: String? {
        if bot == nil { return "This chat is no longer available." }
        if bot?.isFlagged == true { return "This bot no longer runs" }
        if model.isOffline { return "\(model.hostName) is offline." }
        if model.mismatch != nil { return "Update Kith to make calls." }
        return nil
    }

    /// One call at a time: a second tap while the screen is coming up does nothing.
    func startCall() {
        guard callBlock == nil, !calling else { return }
        calling = true
    }

    var conversation: some View {
        chrome(chat)
            .readingConversation(botId)
            .catchUpLifecycle(botId: botId, session: catchUp)
            // Where the room's run stands: on opening it and after every reconnect. The bots in it are named under the title.
            .task(id: model.connection) {
                guard bot?.isGroup == true else { return }
                await model.botGuests.refresh()
                await model.refreshConversation(botId)
                await model.refreshRoomPeople(botId)
                await model.loadRoom(botId)
            }
            .onChange(of: model.photoHere(botId), initial: true) { updatePhotoNotice() }
            .onChange(of: botId) { updatePhotoNotice() }
            // Not on the line's row, which may go while the picker is up.
            .kithSheet(isPresented: $changingPhoto) { profilePhoto?.picker() }
            .onChange(of: model.nameChanges) { Task { await model.rereadHistory(botId) } }
            .kithSheet(isPresented: $roomInfo) {
                if model.myRooms[botId] != nil { MemberRoomInfoView(roomId: botId) } else { RoomInfoView(groupId: botId) }
            }
            .kithSheet(isPresented: $addToGroup) { MemberGroupAddSheet(roomId: botId) }
            .memberRoomRefresh(botId)
            .overlay { ChatClosedCover(botId: botId) }
            .kithSheet(item: Binding<FileDownloads.Export?>(get: {
                guard let item = model.fileDownloads.export, item.botId == botId else { return nil }
                return item
            }, set: { if $0 == nil { model.fileDownloads.dismissExport() } })) { item in
                FileExportSheet(url: item.url) { model.fileDownloads.dismissExport() }
            }
            .kithSheet(item: $botChat) { BotConversationView(botId: botId, peerId: $0.id) }
            .kithSheet(item: $details) { request in
                BotDetailsView(botId: botId, request: request, call: CallAction(blocked: callBlock) {
                    // The call screen can only rise once the sheet is gone.
                    details = nil
                    Task {
                        try? await Task.sleep(for: .milliseconds(450))
                        startCall()
                    }
                })
            }
            .onChange(of: model.focusEntry?.entry) { _, target in
                // A search result inside a folded topic opens it, so the message can be shown.
                guard let target, model.focusEntry?.chat == botId,
                      let group = Topics.groups(in: model.allEntries(botId)).first(where: { $0.contains(target) }) else { return }
                expandedTopics.insert(group.id)
            }
            .kithSheet(item: $titling) { TopicTitleSheet(botId: botId, request: $0) }
            // A topic divider opens its room; closing it comes back to this chat.
            .fullScreenCover(item: $room) { RoomScreen(store: model, topicId: $0.topicId).background(Palette.background) }
            // Taken away with a topic room or an agent-to-agent history open over the chat: they close onto its closed line.
            .onChange(of: model.lostAccess(botId)) { _, lost in
                if lost { (room, botChat) = (nil, nil) }
            }
            // The dividers read their titles from Work's list of topics.
            .task { if model.isOwner, model.work.phase == .idle { await model.work.load() } }
            // The system menu can't be opened for a shot, so the demo shows the dialog its New session row opens.
            .task { if DemoScreens.name == "reply-group-new-session", bot?.isGroup == true { confirmNewSession = true } }
            .kithSheet(isPresented: $editingGroup) {
                GroupEditorView(group: bot)
            }
            .kithDialog("Start a new session?", isPresented: $confirmNewSession,
                          message: bot?.isGroup == true
                            ? "The conversation stays here, but every agent in it starts with a fresh context."
                            : "The conversation stays here, but the agent starts with a fresh context.") {
                [DialogAction("New session") { model.newSession(botId) }]
            }
            .deleteBotConfirmation($confirmDelete) { dismiss() }
            .kithDialog(MemberRoomLogic.leaveTitle(room: leaveName), isPresented: $confirmLeave,
                        message: MemberRoomLogic.leaveMessage(room: leaveName, owner: MemberRoomLogic.ownerName(model.myRooms[botId]))) {
                [DialogAction("Leave", destructive: true) { Task { await model.leaveRoom(botId); dismiss() } }]
            }
    }

    private var leaveName: String { model.myRooms[botId]?.name ?? bot?.name ?? "Room" }

    // MARK: rows

    @ViewBuilder func row(_ item: ChatItem, inTopic: Bool = false) -> some View {
        switch item.kind {
        case .separator(let date):
            TimeSeparator(date: date)
        case .exchanges(let group):
            BotMessageRow(group: group) { botChat = BotChatTarget(id: group.peerId) }
        case .topic(let group):
            topicRow(group)
        case .subject(let group):
            SubjectDivider(title: group.topic.title) { toggleTopic(group.id) }
        case .topicDivider(let topicId, let title):
            SubjectDivider(title: title) { room = RoomRoute(topicId: topicId) }
        case .entry(let e, let groupStart):
            if e.kind == "notice", let id = e.data.routineId {
                Button {
                    openRoutine(id)
                } label: {
                    Label(e.data.text ?? "Routine", systemImage: "clock.arrow.circlepath")
                        .font(.footnote).foregroundStyle(Palette.secondary).padding(.vertical, 10)
                }.buttonStyle(.plain)
            } else {
                entryRow(e, groupStart: groupStart, inTopic: inTopic)
            }
        }
    }

    /// Who a member's question is from, by the name its pointer carries.
    private var cardAgentIds: [String: String] {
        guard model.myRooms[botId] != nil else { return [:] }
        return Dictionary(model.groupAgents(botId).map { ($0.name, $0.id) }, uniquingKeysWith: { a, _ in a })
    }

    /// The folded topic: its card, and when opened the entries it holds as ordinary chat rows.
    func topicRow(_ group: TopicGroup) -> some View {
        let open = isOpen(group)
        return VStack(spacing: 0) {
            TopicCard(group: group, chat: bot, expanded: open, toggle: { toggleTopic(group.id) },
                      rename: { titling = TopicTitling(entry: group.root, current: group.topic.title) },
                      unfold: { model.unfoldTopic(group.root) })
            if open {
                // row -> topicRow -> row is a recursive opaque type; AnyView breaks the cycle.
                ForEach(openRows(group)) { inner in AnyView(row(inner, inTopic: true)) }
            }
        }
    }

    /// The folded entries as ordinary chat rows (no time separators: the room's own flow carries them).
    private func openRows(_ group: TopicGroup) -> [ChatItem] {
        ChatItem.build(group.members, groupingExchanges: true, foldingTopics: false, invitee: model.myRooms[botId] != nil, people: model.hasPeople(botId), agentIds: cardAgentIds).filter {
            if case .separator = $0.kind { return false }
            return true
        }
    }

    func isOpen(_ group: TopicGroup) -> Bool {
        expandedTopics.contains(group.id)
            || model.focusEntry.map { $0.chat == botId && $0.entry.map(group.contains) == true } == true
    }

    func toggleTopic(_ id: String) {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
            if !expandedTopics.insert(id).inserted { expandedTopics.remove(id) }
        }
    }

    func toggleGist(_ id: String) {
        foldEpoch += 1
        withAnimation(Motion.reduced(FoldMotion.spring, reduceMotion)) {
            if !gistOpened.insert(id).inserted { gistOpened.remove(id) }
        }
    }

    /// The whole chat to Gist or Full (the pinch, and the ⋯ menu). Single folds opened by hand start over. The folds
    /// open and close with a spring on height and opacity (the list animates the heights, see `ConversationList`).
    func setGist(_ on: Bool) {
        guard on != gistMode else { return }
        foldEpoch += 1
        gistOpened = []
        gistMode = on
        UIAccessibility.post(notification: .announcement, argument: on ? "Long replies folded" : "Long replies opened")
    }

    /// A finished pinch: folds or opens everything, or says the chat is already there.
    func pinched(_ scale: CGFloat) -> GistSetting.Pinch {
        let outcome = GistSetting.pinch(scale: scale, current: gistMode)
        switch outcome {
        case .fold: setGist(true)
        case .open: setGist(false)
        case .atFoldLimit, .atOpenLimit:
            if let note = GistSetting.limitNote(outcome) { UIAccessibility.post(notification: .announcement, argument: note) }
        case .none: break
        }
        return outcome
    }

    func entryRow(_ e: Entry, groupStart: Bool, inTopic: Bool = false, promptThread: ThreadSummary? = nil) -> some View {
        let replyAction: ((Entry) -> Void)? = canReply(e) ? { reply($0) } : nil
        let missing = missingReplies(e)
        let topicAction: ((Entry) -> Void)? = canMakeTopic(e, inTopic: inTopic)
            ? { titling = TopicTitling(entry: $0, current: Topics.suggestedTitle(for: $0), isNew: true) } : nil
        return ChatRow(entry: e, groupStart: groupStart, chat: bot, onReply: replyAction, onMakeTopic: topicAction, promptThread: promptThread,
                       showsContext: contextLineEntry == e.id,
                       toggleContext: { contextLineEntry = ContextLineToggle.tapped(e.id, open: contextLineEntry) },
                       lateQuote: lateQuote(e),
                       quoteOrigin: quoteOrigin(e),
                       gistMode: gistMode,
                       // A search result or jump lands on the reply itself, so it opens.
                       gistOpened: gistOpened.contains(e.id) || model.focusEntry.map { $0.chat == botId && $0.entry == e.id } == true,
                       toggleGist: { toggleGist(e.id) },
                       cardColumn: bot?.isGroup == true && model.hasPeople(botId))
            .equatable()
            .task(id: missing) {
                // Its thread's older replies are not here yet: bring them in, so the chat has them in order.
                if missing { await model.loadThread(botId, root: e.id) }
            }
    }

    /// Names over quotes only in groups and rooms: in a 1:1 chat there are two speakers and the bubble side says which.
    private var namesQuotes: Bool { bot?.isGroup == true || model.myRooms[botId] != nil }

    /// What a late reply answers: the first line of the message that opened its conversation, when both are known.
    func lateQuote(_ entry: Entry) -> ReplyOrigin? {
        guard entry.data.isLate, let id = entry.data.conversation,
              let opening = model.roomConversations.conversation(id)?.opening,
              let message = model.allEntries(botId).first(where: { $0.id == opening }),
              let line = ReplyQuote.line(of: message) else { return nil }
        return ReplyOrigin(quote: line, entry: message.id, author: namesQuotes ? model.replyName(of: message) : nil)
    }

    /// Where the quote at the top of one's own reply came from: the newest earlier message that quotes as that line.
    func quoteOrigin(_ entry: Entry) -> ReplyOrigin? {
        guard entry.kind == "user", let quote = ReplyQuote.split(entry.data.text ?? "").quote else { return nil }
        return model.replyOrigin(of: entry, quote: quote, inGroup: namesQuotes)
    }

    /// Reply goes to the composer, so it needs one: not a read-only chat, nor a message in a thread a terminal holds
    /// (a task's is the exception: its send takes the task over first).
    func canReply(_ entry: Entry) -> Bool {
        guard bot != nil, bot?.isReadOnly != true, bot?.botGuest == nil, ReplyQuote.line(of: entry) != nil else { return false }
        guard let root = entry.threadId else { return true }
        guard let rootEntry = model.allEntries(botId).first(where: { $0.id == root }) else { return true }
        return rootEntry.data.thread?.isHeldElsewhere != true || (rootEntry.isTask && rootEntry.data.thread?.isHeldByTerminal == true)
    }

    /// Only the owner splits topics off, from a settled message that isn't already in or starting one.
    func canMakeTopic(_ entry: Entry, inTopic: Bool) -> Bool {
        guard !inTopic, model.isOwner, bot != nil, bot?.isReadOnly != true, bot?.botGuest == nil, entry.data.topic == nil else { return false }
        guard entry.kind == "user" || entry.kind == "agent" else { return false }
        return !["sending", "failed", "queued"].contains(entry.data.status ?? "")
    }

    /// Reply quotes the message and, in a bot's tasks, points the box at that message's task.
    func reply(_ entry: Entry) {
        model.replyQuotes[botId] = entry
        if bot?.usesTasks == true { model.target(taskOf: entry) }
    }

    /// A message that starts a thread whose replies were not all loaded (only live ones arrived).
    func missingReplies(_ entry: Entry) -> Bool {
        guard entry.threadId == nil, let summary = entry.data.thread else { return false }
        return ThreadFeed.isMissingReplies(model.replies(botId, root: entry.id), summary: summary)
    }

    // MARK: chrome

    /// The old connection subtitle as a chip under the name; nil while Live (nothing to say).
    var connectionChip: StatusChip.Kind? {
        switch model.shownConnection {
        case .connecting: return .catchingUp
        case .computerOffline, .offline: return .macUnreachable
        case .unauthorized: return .machineTrouble("No access")
        case .unpaired: return .machineTrouble("Not paired")
        case .online: break
        }
        return model.mismatch != nil ? .machineTrouble("Needs update") : nil
    }

    private var connectionDescription: String {
        switch model.shownConnection {
        case .connecting: return "Connecting"
        case .computerOffline, .offline: return "Offline"
        case .unauthorized: return "No access"
        case .unpaired: return "Not paired"
        case .online: break
        }
        if model.mismatch != nil { return "Needs update" }
        switch model.hostRoute {
        case .relay: return "Connected through Cloudflare"
        case .direct: return "Connected over Wi-Fi or Tailscale"
        case nil: return "Connected"
        }
    }

    func openRoutine(_ id: String?) {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
            details = DetailsRequest(tab: .details, routineId: id)
        }
    }

    var menuItems: [MenuItem] {
        var items: [MenuItem] = []
        // Not the owner's computer: only what the host lets a member do (see `ChatMenu`). A bot from outside's chat is
        // read-only: no settings, routines, new session or delete, for owner and member alike.
        switch ChatMenu.thread(isOwner: model.isOwner, isReadOnly: bot?.isReadOnly == true, isGroup: bot?.isGroup == true,
                               isMyRoom: model.myRooms[botId] != nil) {
        case .none: return items
        case .leave: return [MenuItem("Leave", icon: "rectangle.portrait.and.arrow.right", destructive: true) { confirmLeave = true }]
        case .newSession: return [MenuItem("New session", icon: "arrow.counterclockwise") { confirmNewSession = true }]
        case .owner: break
        }
        if let bot, bot.isGroup {
            items.append(MenuItem("Edit group", icon: "person.2") { editingGroup = true })
            items.append(MenuItem(bot.pinned ? "Unpin" : "Pin", icon: "pin") { model.setPinned(bot, !bot.pinned) })
            // Owner only: a member room lives on someone else's computer, so there is no session of ours to restart.
            if model.isOwner {
                items.append(MenuItem("New session", icon: "arrow.counterclockwise") { confirmNewSession = true })
            }
            items.append(MenuItem("Delete group", icon: "trash", destructive: true, divider: true) { confirmDelete = bot })
            return items
        }
        if let bot {
            items.append(MenuItem("Settings", icon: "gearshape") { openSettings() })
            items.append(MenuItem(bot.pinned ? "Unpin" : "Pin", icon: "pin") { model.setPinned(bot, !bot.pinned) })
        }
        items.append(MenuItem("Routines", icon: "clock.arrow.circlepath") {
            openRoutine(nil)
        })
        items.append(MenuItem("New session", icon: "arrow.counterclockwise") { confirmNewSession = true })
        items.append(MenuItem("Delete bot", icon: "trash", destructive: true, divider: true) { confirmDelete = bot })
        return items
    }
}

// MARK: - Chat model

struct ChatItem: Identifiable {
    enum Kind {
        case separator(Date)
        case entry(Entry, groupStart: Bool)
        /// Main chat only: consecutive bot-to-bot exchanges with one peer.
        case exchanges(BotExchangeGroup)
        /// Main chat only: a run the owner split off, folded into one card (see `Topics`).
        case topic(TopicGroup)
        /// An agent's own 1:1 chat only: the divider where the flow goes into a topic (see `TopicDivider`).
        case subject(TopicGroup)
        /// An agent's own 1:1 chat only: the divider where the flow goes into a host topic; a tap opens its room.
        case topicDivider(topicId: String, title: String)
    }

    let id: String
    let kind: Kind

    /// Chat-visible entries plus time separators (gaps > 1 h) and author grouping. A bot's
    /// messages arrive whole (Grok Bot's `send_message`); what it writes along the way is trace.
    ///
    /// `groupingExchanges` builds the main chat, which is flat: every thread's replies are
    /// interleaved with the chat's own messages by time (the host keeps its task and thread model; this is only how
    /// it is shown). Pass all of the chat's entries, threads included.
    static func build(_ allEntries: [Entry], groupingExchanges: Bool = false, foldingTopics: Bool = true,
                      invitee: Bool = false, people: Bool = false, agentIds: [String: String] = [:]) -> [ChatItem] {
        // A wake-up is not part of the conversation: nothing shows it.
        let allEntries = allEntries.contains(where: WakeUp.isWake) ? allEntries.filter { !WakeUp.isWake($0) } : allEntries
        // A topic's entries leave the flat view; its card stands where the topic starts.
        let topics = groupingExchanges && foldingTopics ? Topics.groups(in: allEntries) : []
        let folded = Set(topics.flatMap { $0.members.map(\.id) })
        let entries = folded.isEmpty ? allEntries : allEntries.filter { !folded.contains($0.id) }
        var out: [ChatItem] = []
        var lastDate: Date?
        var lastAuthor: String?
        let flat = groupingExchanges ? flatSlots(entries, topics: topics) : entries.filter(\.isChat).map { Flat.slot(.entry($0)) }
        for flatSlot in flat {
            if case .topic(let group) = flatSlot {
                if lastDate.map({ group.date.timeIntervalSince($0) > 3600 }) ?? true {
                    out.append(ChatItem(id: "sep-\(group.id)", kind: .separator(group.date)))
                }
                lastDate = group.date
                lastAuthor = nil
                out.append(ChatItem(id: group.id, kind: .topic(group)))
                continue
            }
            guard case .slot(let slot) = flatSlot else { continue }
            let date = slot.date
            // Bot-originated messages carry an empty nonce. Their entry IDs
            // distinguish them; only real nonces identify optimistic echoes.
            let id = if case .entry(let e) = slot, e.kind == "user", let nonce = e.data.clientNonce, !nonce.isEmpty { "user-\(nonce)" } else { slot.id }
            if lastDate.map({ date.timeIntervalSince($0) > 3600 }) ?? true {
                out.append(ChatItem(id: "sep-\(id)", kind: .separator(date)))
                lastAuthor = nil
            }
            // A pause starts a person's run again, with their face and time.
            if ChatRuns.lapsed(author: lastAuthor ?? "", previous: lastDate, at: date, people: people) { lastAuthor = nil }
            lastDate = date
            switch slot {
            case .exchanges(let group):
                out.append(ChatItem(id: id, kind: .exchanges(group)))
                lastAuthor = nil
            case .entry(let e):
                // In a group each bot is its own author.
                let author = ThreadFeed.authorKey(e, invitee: invitee)
                // Among other people a card runs with its agent's messages: no second face or name right after one.
                if people, let card = ThreadFeed.groupCard(e, invitee: invitee, agentIds: agentIds) {
                    let owner = card.agent.map { "agent:\($0)" }
                    out.append(ChatItem(id: id, kind: .entry(e, groupStart: owner != nil && owner != lastAuthor)))
                    lastAuthor = owner
                    continue
                }
                out.append(ChatItem(id: id, kind: .entry(e, groupStart: author != lastAuthor)))
                lastAuthor = ThreadFeed.groupKey(e, invitee: invitee)
            }
        }
        return out
    }

    private enum Flat {
        case slot(BotExchangeGroup.Item)
        case topic(TopicGroup)
    }

    /// The flat chat's order: the main chat's slots, every thread's chat-visible replies, by time
    /// (ties keep arrival order). An entry that arrived both in the chat and in a thread fetch shows once.
    private static func flatSlots(_ entries: [Entry], topics: [TopicGroup] = []) -> [Flat] {
        var seen = Set<String>()
        let unique = entries.filter { seen.insert(ThreadFeed.stableId($0)).inserted }
        var all: [Flat] = BotExchangeGroup.collapse(unique.filter { $0.threadId == nil }).map { .slot($0) }
        for e in unique {
            if e.threadId != nil, e.isChat { all.append(.slot(.entry(e))) }
        }
        for group in topics { all.append(.topic(group)) }
        // Dates once, and the sort moves indexes: moving the slots themselves copied an entry per comparison.
        let dates = all.map { f -> Date in
            switch f {
            case .topic(let g): g.date
            case .slot(let s): s.date
            }
        }
        return all.indices.sorted { a, b in dates[a] == dates[b] ? a < b : dates[a] < dates[b] }.map { all[$0] }
    }

    /// Whether this row shows the entry (a search result's message, or a thread reply in the flat chat).
    func holds(entry id: String) -> Bool {
        switch kind {
        case let .entry(entry, _): entry.id == id || ThreadFeed.stableId(entry) == id
        case let .topic(group): group.members.contains { $0.id == id || ThreadFeed.stableId($0) == id }
        case .exchanges, .separator, .subject, .topicDivider: false
        }
    }

    /// The same row, opening its author's run.
    var startingRun: ChatItem {
        guard case let .entry(entry, _) = kind else { return self }
        return ChatItem(id: id, kind: .entry(entry, groupStart: true))
    }

}

/// The start of an empty group chat: who's in it and how the room works.
struct GroupIntroCard: View {
    let group: Bot
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(spacing: 12) {
            if let tiles = model.groupTiles(group) {
                GroupPicture(tiles: tiles, size: 72)
            } else {
                GroupAvatar(members: model.members(of: group), size: 72)
            }
            Text(group.name).kithText(.topBar).foregroundStyle(Palette.ink)
            let names = model.members(of: group).map(\.name)
            if group.name != names.joined(separator: ", ") {
                Text(names.joined(separator: " · "))
                    .kithText(.secondary)
                    .foregroundStyle(Palette.muted)
                    .multilineTextAlignment(.center)
            }
            if !group.description.isEmpty {
                Text(group.description)
                    .kithText(.secondary)
                    .foregroundStyle(Palette.muted)
                    .multilineTextAlignment(.center)
            }
            Text("Everyone answers in turn. @mention a bot to ask just that one.")
                .kithText(.secondary)
                .foregroundStyle(Palette.muted)
                .multilineTextAlignment(.center)
                .padding(.top, 4)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 24)
    }
}

struct IntroCard: View {
    let bot: Bot
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(spacing: 12) {
            BotAvatar(bot: bot, size: 72)
            Text(bot.name).kithText(.agentName).foregroundStyle(Palette.ink)
            Text(bot.managedWorkspace ? "\(model.backendName(bot.backend)) · Personal workspace" : "\(model.backendName(bot.backend)) in \(bot.cwd)")
                .kithText(.secondary)
                .foregroundStyle(Palette.muted)
                .multilineTextAlignment(.center)
            if !bot.description.isEmpty {
                Text(bot.description)
                    .kithText(.secondary)
                    .foregroundStyle(Palette.muted)
                    .multilineTextAlignment(.center)
            }
            Text("Tell it what you need. You'll get a notification when it's done or needs you.")
                .kithText(.secondary)
                .foregroundStyle(Palette.muted)
                .multilineTextAlignment(.center)
                .padding(.top, 4)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 24)
    }
}

extension ThreadView {
    public var body: some View {
        conversation
            .askChatHost(chat: botId)
            .groupRoutineHost()
            #if DEBUG
            // Simulator checks cannot pinch: `-kithDemoPinch` spreads, pinches and spreads again, then pinches past the limit.
            .task {
                guard ProcessInfo.processInfo.arguments.contains("-kithDemoPinch") else { return }
                for scale in [1.5, 0.6, 1.5, 0.6, 0.6] as [CGFloat] {
                    try? await Task.sleep(for: .seconds(4))
                    _ = pinched(scale)
                }
            }
            .task {
                if ProcessInfo.processInfo.arguments.contains("-kithDemoArrive") { await model.demoArrivals(chat: botId) }
            }
            #endif
            .onChange(of: model.pendingThread, initial: true) { _, pending in
                guard let pending, pending.chat == botId else { return }
                model.pendingThread = nil
                // The same path as a search result: the list waits for the row, scrolls to it and flashes it once.
                // A jump already asked for in this chat (a Feed post inside a thread) keeps its own target.
                guard model.focusEntry?.chat != botId else { return }
                model.focusEntry = BotStore.FocusEntry(chat: botId, entry: pending.root)
            }
            .focusJump(chat: botId, model: model, entries: { model.allEntries(botId) }, canLoadOlder: { model.canLoadOlder(botId) },
                       loadOlder: { await model.loadOlder(botId) }, loadThread: { await model.loadThread(botId, root: $0) },
                       onGone: { following = true })
            // The threads the reader has unread replies in are on screen too: read them.
            .background {
                ForEach(readThreads, id: \.self) { Color.clear.readingConversation(botId, thread: $0) }
            }
    }

    /// Roots of the threads this chat shows replies of that have something unread, and the current task.
    private var readThreads: [String] {
        let roots = model.chat(botId).filter { ($0.data.thread?.unread ?? 0) > 0 }.map(\.id)
        return Array(Set(roots + [Tasks.current(in: model.chat(botId))?.id].compactMap { $0 }))
    }

    /// What is working in this chat: the main conversation, the current task's lane, or any other lane of the chat
    /// (an older task still going). The chat's one working line shows it.
    private var workingLane: WorkingLane? {
        guard let bot, !model.isOffline, model.showsWorking(bot) else { return nil }
        let lanes = [WorkingLane(chat: botId, thread: nil), WorkingLane(chat: botId, thread: Tasks.current(in: model.chat(botId))?.id)]
        if let lane = lanes.first(where: { bot.isWorking(in: $0.chat, thread: $0.thread) }) { return lane }
        return bot.workingLanes?.first { $0.chat == botId }
    }

    /// iPhone's messages: all this device has, earlier ones from the computer as the reader
    /// scrolls up; the chat follows the newest message until they scroll away, and a reply is
    /// revealed steadily as it's written.
    var transcript: some View {
        // Only the owner's own 1:1 chat is the clean one: a group, a guest chat and a member's view never carry who
        // prompted, or what the host files in a room.
        let ownerChat = model.isOwner && bot.map { !$0.isGroup && $0.botGuest == nil } == true
        var items = ChatItem.build(ownerChat ? MainChat.visible(model.allEntries(botId)) : model.allEntries(botId), groupingExchanges: true,
                                   invitee: model.myRooms[botId] != nil, people: model.hasPeople(botId), agentIds: cardAgentIds)
        if ownerChat {
            items = TopicDivider.insert(into: TopicDivider.insert(into: items), titles: { model.work.items[$0]?.title })
        }
        var rows: [ConversationRow] = []
        if moreOnComputer {
            rows.append(ConversationRow("earlier") {
                Spinner(size: 14)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                    .accessibilityLabel("Loading earlier messages")
                    // A chat shorter than the screen never scrolls, so showing the row is the trigger.
                    .onAppear { showEarlier() }
            })
        }
        if !moreOnComputer, let welcome = model.myRooms[botId]?.welcome ?? bot?.welcome {
            rows.append(ConversationRow("welcome") {
                WelcomeCard(welcome: welcome, isRoom: model.myRooms[botId] != nil) { item in
                    if model.bots[item.id] != nil { model.selection = item.id }
                }
            })
        }
        // The welcome card says who shared what, so it replaces the older intros and the "shared with you" note.
        let welcomed = (model.myRooms[botId]?.welcome ?? bot?.welcome) != nil
        if !moreOnComputer, let bot, model.myRooms[botId] != nil {
            rows.append(ConversationRow("member-start") { MemberStartLines(room: bot.name, owner: MemberRoomLogic.ownerName(model.myRooms[botId])) })
            if !welcomed { rows.append(ConversationRow("member-top") { MemberGroupTopNote(room: botId) }) }
        }
        if items.isEmpty, let bot, !welcomed {
            rows.append(ConversationRow("intro") {
                if bot.isGroup { GroupIntroCard(group: bot).padding(.top, 40) } else { IntroCard(bot: bot).padding(.top, 40) }
            })
        }
        let ends = ThreadFeed.endLines(items, conversations: bot?.isGroup == true ? model.roomConversations.ended(chat: botId, lane: nil) : [])
        // Only the newest run offers more turns, and only while no run is open.
        let newest = model.roomConversations.open(chat: botId, lane: nil) == nil ? model.roomConversations.latest(chat: botId, lane: nil)?.conversation : nil
        // Under the newest message until it has been read, then where it was.
        let notice = photoNoticeIndex(in: items)
        for (index, item) in items.enumerated() {
            if index == notice { rows.append(photoNoticeRow()) }
            // Under the line a message says again who sent it.
            let shown = index == notice ? item.startingRun : item
            let mine = if case let .entry(e, _) = item.kind { model.isOwnMessage(e) } else { false }
            rows.append(ConversationRow(item.id, isOwnMessage: mine) { row(shown) })
            for run in ends[item.id] ?? [] {
                guard let line = run.endLine else { continue }
                rows.append(ConversationRow("end-\(run.conversation)", trails: true) {
                    RoomEndLineView(line: line, more: run.conversation == newest ? {
                        model.send(RoomEndLine.moreText, to: botId, budget: RoomEndLine.moreTurns)
                    } : nil)
                })
            }
        }
        // Right under the newest message; a member's read point is per stay, so a new stay has none.
        if bot?.isGroup == true {
            let key = CatchUpLogic.key(room: botId, stay: model.myRooms[botId]?.stay)
            let offer = CatchUpLogic.offer(entries: model.allEntries(botId), point: catchUp.point(forKey: key), ceiling: catchUp.ceiling, canLoadOlder: moreOnComputer)
            if offer != nil || ![.idle, .dropped].contains(catchUp.phase) {
                rows.append(ConversationRow("catch-up", trails: true) { CatchUpLine(botId: botId, offer: offer, session: catchUp) })
            }
        }
        if let room = model.myRooms[botId], let asked = MemberRoomLogic.askedLine(entries: model.chat(botId), agents: MemberRoomLogic.agentNames(room)),
           !(model.chat(botId).last.map(MemberGroupLogic.isPointer) ?? false) {
            rows.append(ConversationRow("asked", trails: true) { AskedLine(text: asked) })
        }
        // After the lines about the newest message.
        if notice == items.count { rows.append(photoNoticeRow()) }
        // Offline, "working" is only what the computer last said; don't show it as live. In a group the live line above
        // the box says who is working, so the chat shows it once.
        // A task's work shows on the live line over the box (with its Stop), not in the transcript.
        if let bot, let lane = workingLane, !(bot.isGroup && model.roomConversations.open(chat: botId, lane: nil) != nil),
           lane.thread == nil {
            rows.append(ConversationRow("working", trails: true) {
                if bot.isGroup, model.hasPeople(botId) {
                    let agent = model.members(of: bot).first { $0.isWorking(in: botId, thread: lane.thread) }?.id
                    let last: Entry? = if case let .entry(e, _) = items.last?.kind { e } else { nil }
                    GroupWorkingRow(room: botId, bot: bot, agentId: agent, groupStart: agent.map { id in
                        ThreadFeed.workingStartsRun(agent: id, after: last, invitee: model.myRooms[botId] != nil, at: .now)
                    } ?? false)
                } else {
                    WorkingIndicator(bot: bot, thinking: model.currentThinking(botId, thread: lane.thread))
                        .padding(.top, 6)
                }
            })
        }
        // The row holding the message a search result pointed at.
        let focus = model.focusEntry.flatMap { $0.chat == botId ? $0.entry : nil }
            .flatMap { entry in items.first { $0.holds(entry: entry) }?.id }
        // Pull to refresh reconnects, like Reconnect in the computer menu, until the link is back.
        return ConversationList(rows: rows, following: $following, onUserScroll: { contextLineEntry = nil }, keepPlace: foldEpoch,
                                onPinch: { pinched($0) }, focus: focus, focused: { settleFocus(in: items) }, nearTop: { showEarlier() }, refresh: {
            model.restartStream()
            _ = try? await model.ready()
        })
    }

    /// The search result was shown: what held it stays open once the focus is gone (its reply, its run).
    private func settleFocus(in items: [ChatItem]) {
        if let f = model.focusEntry, f.chat == botId, let entry = f.entry {
            gistOpened.insert(entry)
        }
        model.focusEntry = nil
    }

    private var moreOnComputer: Bool {
        model.canLoadOlder(botId)
    }

    /// The reader scrolled up to the top: fetch earlier messages from the computer.
    private func showEarlier() {
        guard moreOnComputer, !loadingEarlier else { return }
        loadingEarlier = true
        Task {
            await model.loadOlder(botId)
            loadingEarlier = false
        }
    }

    /// The sky strip and top bar replace the system navigation bar; the folder chip sits under it.
    func chrome(_ content: some View) -> some View {
        content
            .hidesSystemNavigationBar()
            .background { Palette.background.ignoresSafeArea() }
            .safeAreaInset(edge: .top, spacing: 0) {
                VStack(spacing: 4) {
                    topBar
                    if bot?.isGroup == true {
                        // The room's project: the owner's alone (`roomFolder` is nil for a person in the room).
                        if model.roomFolder(botId) != nil {
                            RoomProjectChip(groupId: botId)
                                .frame(maxWidth: .infinity)
                                .padding(.horizontal, KithSpacing.gutter)
                        }
                    } else if model.placeFolder(botId, thread: nil) != nil {
                        PlaceFolderChip(botId: botId)
                            .frame(maxWidth: .infinity)
                            .padding(.horizontal, KithSpacing.gutter)
                    }
                }
                .padding(.bottom, 4)
                .background(alignment: .top) {
                    // Rows scroll under the bar. The sky is cut to the bar's own height (its image is taller than the bar)
                    // and fades out over the bottom of it, so messages stay visible right under the cloud.
                    Palette.background.ignoresSafeArea(edges: .top)
                        .overlay(alignment: .top) {
                            SkyBackground(.header)
                                .mask(alignment: .top) {
                                    LinearGradient(stops: [.init(color: .black, location: 0.7), .init(color: .clear, location: 1)],
                                                   startPoint: .top, endPoint: .bottom)
                                }
                        }
                        .clipped()
                        .ignoresSafeArea(edges: .top)
                        .overlay(alignment: .bottom) {
                            LinearGradient(colors: [Palette.background, Palette.background.opacity(0)], startPoint: .top, endPoint: .bottom)
                                .frame(height: 12).offset(y: 12).allowsHitTesting(false)
                        }
                }
            }
    }

    /// Back, the bot's picture and name (they open the agent sheet), the phone and the ••• menu. Under the name: a
    /// chip when the computer isn't Live, or "using the computer" while the agent has the screen.
    private var topBar: some View {
        // The name sits in the middle of the bar; the narrow layout (small phones, long names) gives the buttons room first.
        ViewThatFits(in: .horizontal) {
            ZStack {
                HStack(spacing: 8) { backButton; Spacer(minLength: 0); callOrAddButton; menuButton }
                titleButton.padding(.horizontal, 108)
            }
            HStack(spacing: 8) { backButton; titleButton.frame(maxWidth: .infinity); callOrAddButton; menuButton }
        }
        .padding(.horizontal, KithSpacing.gutter)
        .padding(.top, 4)
    }

    private var backButton: some View { TopGlassButton("Back", systemImage: "chevron.left") { dismiss() } }

    /// An invited person's group has no call: its + brings in one of her agents.
    @ViewBuilder private var callOrAddButton: some View {
        if model.myRooms[botId] != nil {
            TopGlassButton("Add to this group", systemImage: "plus") { addToGroup = true }
        } else {
            callButton
        }
    }

    @ViewBuilder private var callButton: some View {
        if bot?.isReadOnly != true { callTopButton }
    }

    private var callTopButton: some View {
        TopGlassButton("Call", systemImage: "phone.fill", action: startCall)
            .disabled(callBlock != nil || calling)
            .opacity(callBlock != nil ? 0.4 : 1)
            .accessibilityHint(callBlock ?? "")
            .help(callBlock ?? "Call \(bot?.name ?? "")")
    }

    private var menuButton: some View {
        TopGlassMenu("\(bot?.name ?? "Conversation") actions", systemImage: "ellipsis") { menuContent }
    }

    /// The picture and name open the agent sheet; the status chip sits under them.
    private var titleButton: some View {
        VStack(spacing: 2) {
            Button(action: openDetails) {
                HStack(spacing: 8) {
                    if let bot, bot.isGroup, let tiles = model.groupTiles(bot) {
                        // With people in it: the picture beside the name and who is in it.
                        GroupPicture(tiles: tiles, size: 36)
                        VStack(alignment: .leading, spacing: 0) {
                            Text(bot.name).kithText(.topBar).foregroundStyle(Palette.ink).lineLimit(1).truncationMode(.tail)
                            if let names = groupNames { Text(names).kithText(.secondary).foregroundStyle(Palette.mutedOnSky).lineLimit(1) }
                        }
                    } else if let bot {
                        if bot.isGroup {
                            GroupAvatar(members: model.members(of: bot), size: KithSize.botAvatarTopBar)
                        } else {
                            BotAvatar(bot: bot, size: KithSize.botAvatarTopBar).overlay { ChatAskRing(chat: botId) }
                        }
                    }
                    if !peopleTitle {
                        Text(bot?.name ?? "")
                            .kithText(bot?.isGroup == true ? .topBar : .agentName)
                            .foregroundStyle(Palette.ink)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(bot?.name ?? "Conversation"), details")
            if !peopleTitle, let names = groupNames {
                Text(names).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(1)
            }
            statusLine
        }
    }

    /// A group with other people in it, whose title holds the picture, the name and the people together.
    private var peopleTitle: Bool { bot.map { $0.isGroup && !model.groupFaces($0.id).isEmpty } == true }

    /// Under a group's title: who is in it, agents then the bots someone brought in. Nil when the title already says so.
    private var groupNames: String? {
        guard let bot, bot.isGroup else { return nil }
        // An invited person has no bots of the room's: Kai, you, then its agents.
        if let room = model.myRooms[botId] {
            return MemberGroupLogic.subtitle(owner: MemberRoomLogic.ownerName(room), agents: model.groupAgents(botId), members: room.members)
        }
        let names = (model.members(of: bot).map(\.name) + model.guestMembers(of: bot).map(\.name)).joined(separator: ", ")
        // The owner's room with people in it: "Jasmine, you, coder, video" (the people first, then the owner as "you").
        let people = model.roomPeopleNames(botId)
        if !people.isEmpty { return RoomPeopleLogic.ownerSubtitle(people: people, agents: names) }
        return names.isEmpty || names == bot.name ? nil : names
    }

    /// Whether this bot is operating the computer's screen right now.
    private var usingComputer: Bool { model.screen?.agentBot == botId }

    @ViewBuilder private var statusLine: some View {
        if usingComputer {
            Button { model.screenRequest = ScreenRequest(watching: botId) } label: {
                Label("using the computer", systemImage: "display")
                    .kithText(.secondary).foregroundStyle(Palette.muted)
                    .symbolEffect(.pulse, options: .repeating)
                    .frame(minHeight: 44)
            }
            .buttonStyle(.plain)
            .accessibilityHint("Shows the computer's screen")
        } else if let kind = connectionChip {
            StatusChip(kind)
                .help("\(model.hostName) · \(connectionDescription)")
        } else if let kind = ThreadFeed.writerChip(ThreadFeed.heldTask(in: model.chat(botId))?.data.thread, mac: model.hostName) {
            StatusChip(kind, tint: AgentTint.resolve(bot?.avatarColor))
        }
    }

    @ViewBuilder private var menuContent: some View {
        Text("\(model.hostName) · \(model.connectionLabel)")
        Button("Reconnect", systemImage: "arrow.clockwise") { model.restartStream() }
        if model.screen != nil {
            Button("Show the computer", systemImage: "display") {
                model.screenRequest = usingComputer ? ScreenRequest(watching: botId) : ScreenRequest()
            }
        }
        if bot?.isGroup != true, bot?.isReadOnly != true, let root = Tasks.current(in: model.chat(botId)), let bot {
            Button("Copy resume command", systemImage: "terminal") { Pasteboard.copy(root.resumeCommand(agent: bot.name)) }
        }
        Divider()
        if let onShare, bot?.isReadOnly != true {
            Button("Share access…", systemImage: "person.badge.plus", action: onShare)
        }
        if bot?.isReadOnly != true { Button("Details", systemImage: "info.circle", action: openDetails) }
        Button(gistMode ? "Open every long reply" : "Fold long replies",
               systemImage: gistMode ? "arrow.up.left.and.arrow.down.right" : "arrow.down.right.and.arrow.up.left") { setGist(!gistMode) }
        ForEach(menuItems) { item in
            if item.divider { Divider() }
            Button(role: item.destructive ? .destructive : nil, action: item.action) {
                if let icon = item.icon { Label(item.title, systemImage: icon) } else { Text(item.title) }
            }
        }
    }

    private func openDetails() {
        guard bot?.isReadOnly != true else { return }
        if bot?.isGroup == true { roomInfo = true } else { details = DetailsRequest() }
    }

    func openSettings() {
        details = DetailsRequest(tab: .settings)
    }
}
