import KithKit
import Foundation
import os
#if canImport(UIKit)
import UIKit
#endif

private let log = Logger(subsystem: "com.yingkailiao.kith", category: "BotStore")

extension BotStore {
    /// The client while the link is really up: not during a reconnect the grace period keeps
    /// quiet, nor right after coming back to the foreground, when the old link is already gone.
    var live: HostClient? {
        connection == .online && heldDrop == nil && eventsTask != nil && !retired ? client : nil
    }

    /// The client once the link is up. A reconnect in progress is waited out (headers show it,
    /// see `shownConnection`), and an unreachable computer gets one fresh attempt first. A computer
    /// that is off or refusing this device throws at once; so does a reconnect that outlasts `deadline`.
    func ready(until deadline: ContinuousClock.Instant? = nil) async throws -> HostClient {
        let deadline = deadline ?? .now + actionPatienceDuration
        var counted = false
        var retried = false
        defer { if counted { Motion.animate { waiting -= 1 } } }
        while !retired {
            if let live { return live }
            switch connection {
            case .online, .connecting: break
            case .offline where !retried:
                // The link retries on a backoff of up to 30 s: with someone waiting, try now.
                retried = true
                restartStream()
            case .offline, .unpaired: throw HostError.unreachable
            // The relay reports when it comes back, so there is no attempt of ours to wait for.
            case let .computerOffline(lastSeen): throw HostError.computerOffline(lastSeen: lastSeen)
            case let .unauthorized(message): throw HostError.unauthorized(message)
            }
            guard ContinuousClock.now < deadline else { break }
            if !counted {
                counted = true
                Motion.animate { waiting += 1 }
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw HostError.unreachable
    }

    /// Runs `op` once the link is up. With `replay`, only for calls the computer can safely get
    /// twice, a call the link dropped under is tried again after the reconnect.
    func withLink<T>(replay: Bool = false, _ op: @MainActor (HostClient) async throws -> T) async throws -> T {
        let deadline = ContinuousClock.now + actionPatienceDuration
        while true {
            let client = try await ready(until: deadline)
            do {
                return try await op(client)
            } catch let error as HostError where replay && error.isTransient && ContinuousClock.now < deadline {
                log.info("retrying after: \(error.localizedDescription)")
                try await Task.sleep(for: .milliseconds(500))
            }
        }
    }

    /// Fire-and-forget actions; only what waiting and retrying couldn't settle reaches the dialog.
    /// `rollback` undoes an optimistic local change when the host refuses or can't be reached.
    private func perform(replay: Bool = false, rollback: (@MainActor () -> Void)? = nil, _ op: @escaping @MainActor (HostClient) async throws -> Void) {
        Task {
            do {
                try await withLink(replay: replay, op)
            } catch {
                rollback?()
                lastError = error.localizedDescription
            }
        }
    }

    /// Stops the bot in its chat, or in the thread on `thread`; its other places keep working.
    /// A second tap while the first call is on its way sends nothing (`stopping` disables the buttons).
    public func stop(_ botId: String, thread: String? = nil) {
        let key = Self.stopKey(botId, thread)
        guard stopping.begin(key) else { return }
        Task {
            defer { stopping.end(key) }
            do {
                try await withLink(replay: true) { try await $0.stop(botId, thread: thread) }
            } catch {
                // A member's Stop is scoped to their own turns: a refusal (nothing of theirs running, a host before it, a
                // stay that ended) is no error to show; the room list says whether the room closed.
                if myRooms[botId] != nil { await refreshMyRooms() } else { lastError = error.localizedDescription }
            }
        }
    }
    public func isStopping(_ botId: String, thread: String? = nil) -> Bool { stopping.contains(Self.stopKey(botId, thread)) }
    private static func stopKey(_ botId: String, _ thread: String?) -> String { "\(botId)/\(thread ?? "")" }
    /// Accepts an incoming call; false when another device or the timeout got there first (it is then gone).
    /// On success the call stays listed until `dismissCall`, so the screen can hand over to the call without a gap.
    public func acceptCall(_ call: IncomingCall) async -> Bool {
        if let client, (try? await client.callAccept(call.id)) != nil { return true }
        dismissCall(call.id)
        return false
    }

    /// Accepts a call the system call UI answered, possibly before this app has a link: connects first.
    /// The link is held until `releaseCall`, so a backgrounded app keeps it for the voice call that follows.
    public func answerCall(_ id: String) async -> Bool {
        holdCall(id)
        if (try? await withLink { try await $0.callAccept(id) }) != nil { return true }
        releaseCall(id)
        return false
    }

    /// Keeps the link up for a call the system call UI is ringing, so its event reaches a backgrounded app.
    public func holdCall(_ id: String) {
        guard !retired else { return }
        callHolds.insert(id)
        if streamTask == nil { restartStream() }
    }

    public func releaseCall(_ id: String) {
        guard callHolds.remove(id) != nil, !isActive, voiceCalls.isEmpty, callHolds.isEmpty, !retired else { return }
        setActive(false)
    }

    /// Declines a call by id, for a ring the system call UI showed before this app saw the event.
    public func declineCall(id: String) {
        incomingCalls.removeAll { $0.id == id }
        perform { try await $0.callDecline(id) }
    }

    public func dismissCall(_ id: String) { incomingCalls.removeAll { $0.id == id } }

    public func declineCall(_ call: IncomingCall) {
        incomingCalls.removeAll { $0.id == call.id }
        perform { try await $0.callDecline(call.id) }
    }

    /// Drops the calls whose ring is over (the host's "missed" may not reach a device that lost the link).
    public func expireCalls() {
        let left = IncomingCalls.expire(incomingCalls)
        if left.count != incomingCalls.count { incomingCalls = left }
    }

    /// The accepted call is live: the agent speaks first (once per call).
    public func greetCall(_ id: String) {
        guard greeted.insert(id).inserted else { return }
        perform { try await $0.callGreet(id) }
    }

    /// The call connected: its chat line goes in now, where the call began. Yields nil on a computer
    /// older than this (or a failure), and `finishCall` then writes the old end-of-call line.
    public func startCall(_ botId: String) -> Task<String?, Never> {
        Task { try? await withLink { try await $0.startCall(botId) } }
    }

    /// The call ended: its length goes on the line `startCall` made. `started` is nil when the call never connected.
    public func finishCall(_ botId: String, started: Task<String?, Never>?, seconds: Int) {
        Task {
            let entryId = await started?.value
            if started != nil, entryId == nil {
                try? await withLink(replay: true) { try await $0.logCall(botId, seconds: seconds) }
                return
            }
            // A computer older than endCall just doesn't learn the call ended; there is no line to write.
            try? await withLink(replay: true) { try await $0.endCall(botId, entryId: entryId, seconds: seconds) }
        }
    }

    public func logCall(_ botId: String, seconds: Int) { perform { try await $0.logCall(botId, seconds: seconds) } }
    public func newSession(_ botId: String) { perform { try await $0.newSession(botId) } }

    // MARK: remote screen

    /// Takes control from bots (they can still look) or hands it back.
    public func screenTakeover(_ on: Bool) {
        perform(replay: true) { [weak self] in self?.screen = try await $0.screenTakeover(on) }
    }

    /// Quick reactions offered on every message (Slack's hover bar).
    public static let quickReactions = ["👍", "❤️", "😂", "🎉", "👀", "✅"]

    /// Toggles the user's reaction; shown at once, then replaced by the host's copy.
    public func react(_ entry: Entry, _ emoji: String) {
        guard let i = entries[entry.botId]?.firstIndex(where: { $0.id == entry.id }) else { return }
        var reactions = entries[entry.botId]?[i].data.reactions ?? []
        if let at = reactions.firstIndex(of: emoji) { reactions.remove(at: at) } else { reactions.append(emoji) }
        let previous = entries[entry.botId]?[i].data.reactions
        entries[entry.botId]?[i].data.reactions = reactions
        perform(rollback: { [weak self] in
            guard let self, let at = self.entries[entry.botId]?.firstIndex(where: { $0.id == entry.id }) else { return }
            self.entries[entry.botId]?[at].data.reactions = previous
        }) { client in
            let e = try await client.react(entryId: entry.id, emoji: emoji)
            self.upsert(e)
        }
    }

    /// Takes back a message that still waits for its turn (the host marks it cancelled), or, in a group room, a sent one inside
    /// its window (the host leaves a tombstone, see `RoomUnsend`). The row changes only on the host's answer: a refusal ("It's
    /// too late to unsend this message.") shows its words and leaves the row as it was.
    public func unsend(_ entry: Entry) {
        Task {
            do {
                self.upsert(try await withLink { try await $0.unsend(botId: entry.botId, entryId: entry.id) })
            } catch {
                lastError = error.localizedDescription
                // A stay that ended is told by the room list, which then closes the room.
                if myRooms[entry.botId] != nil, MemberRoomLogic.isClosedRefusal(error) { await refreshMyRooms() }
            }
        }
    }

    /// `fromFeed`: a refusal because the card closed meanwhile is no error there; the Feed reads its list again and the
    /// card goes.
    public func respond(_ entry: Entry, option: String?, fromFeed: Bool = false) {
        guard answering[entry.id] == nil else { return }
        // A person's proposal to let someone in: the answer carries the invite link, which only the share sheet gets.
        if RoomInviteLogic.isCard(entry), let option { return answerRoomInvite(entry, option: option, fromFeed: fromFeed) }
        Motion.animate { answering[entry.id] = option ?? "" }
        Task {
            do {
                try await withLink(replay: true) { try await $0.respondPermission(entryId: entry.id, optionId: option) }
                // The card's own update follows on the events stream; hold the spinner until then.
                try? await Task.sleep(for: .seconds(2))
            } catch {
                if fromFeed, isOwner {
                    await feed.loadAsks()
                    if feed.asks[entry.id] != nil { lastError = error.localizedDescription }
                } else {
                    lastError = error.localizedDescription
                }
            }
            Motion.animate { answering[entry.id] = nil }
        }
    }

    /// Sends the key an Access or Key card asked for to the computer's Keychain. Keeps nothing: the values pass through
    /// this call and are not stored, retried from a queue, logged or echoed into the entry. Throws the host's text so
    /// the card can show it and stay open. No replay: a key goes once per tap.
    public func provideSecret(_ entry: Entry, account: String?, values: [String: String]) async throws {
        #if DEBUG
        if DemoScreens.active { try await Task.sleep(for: .milliseconds(600)); return }
        #endif
        _ = try await withLink { try await $0.provideSecret(entryId: entry.id, account: account, values: values) }
    }

    /// This account owns the computer: only the owner's hello has no member grant list. Until the Mac says hello, what
    /// was stored stands (`knownMember`); with nothing stored it is the owner, who must not lose controls offline.
    public var isOwner: Bool {
        if let hello { return hello.grantedAgents == nil }
        return knownMember != true
    }

    /// Members' devices waiting for the owner. A member, or a computer older than this, refuses: nothing waits then.
    func refreshAccessRequests() async {
        guard let client else { return }
        accessRequests = (try? await client.accessRequests()) ?? []
    }

    /// Answers a member's device. The computer refuses a request that isn't a member's (the owner's own new devices
    /// are approved at the computer). Returns the error to show, or nil.
    public func decideAccessRequest(_ request: MemberAccessRequest, approve: Bool) async -> String? {
        guard let client else { return "Not connected to \(hostName)." }
        do {
            try await client.decideAccessRequest(request.requestId, approve: approve)
            accessRequests.removeAll { $0.requestId == request.requestId }
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    /// The owner's Stop on a card's held row: ends the old run that holds the card's session. One at a time per
    /// session (a second tap, or the same session's other card, does nothing while it runs). The cards' rows close
    /// when the host clears `held` on their entries, not here.
    public func stopHolder(for entry: Entry) {
        guard let held = entry.data.held, holderPhases[held.session] != .stopping else { return }
        Motion.animate { holderPhases[held.session] = .stopping }
        Task {
            var phase: HeldRunModel.Phase?
            do {
                let result = try await withLink(replay: true) { try await $0.stopHolder(session: held.session) }
                if result.ownTurn != nil {
                    phase = HeldRunModel.ownTurnPhase
                } else if result.stillEnding != nil {
                    phase = HeldRunModel.stillEndingPhase
                } else if result.cantStop != nil {
                    phase = HeldRunModel.cantStopPhase
                } else if result.stopped != nil {
                    Motion.animate { stoppedRuns[entry.id] = StoppedRun(kind: held.kind, at: .now) }
                }
            } catch {
                phase = HeldRunModel.failure(for: error, mac: hostName)
            }
            #if canImport(UIKit)
            UINotificationFeedbackGenerator().notificationOccurred(phase == nil ? .success : .error)
            #endif
            Motion.animate { holderPhases[held.session] = phase }
        }
    }

    struct ReadingScope: Hashable {
        let botId: String
        let thread: String?
    }

    /// Views register only while visible in an active scene. Multiple windows may
    /// read the same conversation without unregistering each other.
    func setReading(_ token: UUID, botId: String, thread: String?, active: Bool) {
        if active {
            let scope = ReadingScope(botId: botId, thread: thread)
            readingViews[token] = scope
            if connection == .online { markRead(botId, thread: thread) }
        } else {
            readingViews[token] = nil
        }
    }

    /// The conversations on screen this event lands in, read once the batch it came in is applied (`flushAcks`): a
    /// catch-up of a chat on screen is one read receipt, not one per message.
    func noteVisibleConversations(_ botId: String, entry: Entry? = nil) {
        guard connection == .online else { return }
        for scope in readingViews.values where scope.botId == botId {
            if let entry, (!entry.isChat || entry.threadId != scope.thread) { continue }
            pendingAcks.insert(scope)
        }
    }

    func flushAcks() {
        let acks = pendingAcks
        pendingAcks = []
        for scope in acks { markRead(scope.botId, thread: scope.thread) }
    }

    /// Whether the chat (or a thread of it) is on screen now.
    public func isReading(_ botId: String) -> Bool { readingViews.values.contains { $0.botId == botId } }

    /// The main chat on screen (or the thread on `thread`) is read; the host ignores it
    /// when nothing there is unread.
    public func markRead(_ botId: String, thread: String? = nil) {
        if thread == nil, myRooms[botId] != nil {
            bots[botId]?.unread = 0
            if bots[botId]?.unreadPeople != nil { bots[botId]?.unreadPeople = 0 }
        }
        // Entry events may arrive before the roster's unread count. The host is
        // authoritative and treats a redundant scoped acknowledgement as a no-op.
        Task {
            // Opening a cached conversation can race the foreground reconnect.
            // This background acknowledgement must never interrupt the conversation.
            if live == nil {
                try? await Task.sleep(for: initialGraceDuration)
            }
            guard !Task.isCancelled, isActive, let client = live else { return }
            do {
                try await client.markRead(botId, threadId: thread)
            } catch {
                // The visible scope is acknowledged again when the link recovers.
                log.debug("read acknowledgement deferred: \(error.localizedDescription)")
            }
        }
    }

    /// The roster's "Mark as read": the chat and all its threads.
    public func markAllRead(_ botId: String) {
        guard (bots[botId]?.unread ?? 0) > 0 else { return }
        bots[botId]?.unread = 0
        if bots[botId]?.unreadPeople != nil { bots[botId]?.unreadPeople = 0 }
        // In a person's room it moves only their own marker, and a host before this refuses: nothing to show.
        if myRooms[botId] != nil { markRead(botId); return }
        perform(replay: true) { try await $0.markRead(botId, all: true) }
    }

    /// Changes one setting: shown at once, then sent alone (the host merges it), and put back if the host refuses.
    private func setting<Value: Encodable & Sendable>(_ bot: Bot, _ key: String, _ value: Value, _ path: WritableKeyPath<Bot, Value>) {
        let previous = bots[bot.id]?[keyPath: path]
        bots[bot.id]?[keyPath: path] = value
        perform(replay: true, rollback: { [weak self] in
            if let previous { self?.bots[bot.id]?[keyPath: path] = previous }
        }) { try await $0.updateBotSetting(bot.id, key, value) }
    }

    public func setPinned(_ bot: Bot, _ pinned: Bool) {
        setting(bot, "pinned", pinned, \.pinned)
    }

    /// A palette colour for the bot's body (`AvatarPalette.Swatch.stored`).
    public func setAvatarColor(_ bot: Bot, _ color: String) {
        setting(bot, "avatarColor", color, \.avatarColor)
    }

    /// A group's notify: the same `notify` setting an agent's Advanced switch writes; last write wins.
    public func setNotify(_ bot: Bot, _ on: Bool) {
        setting(bot, "notify", Bool?.some(on), \.notify)
    }

    public func setHidden(_ bot: Bot, _ hidden: Bool) {
        if hidden { ChatDonation.forget(botId: bot.id, computerId: computer.id) }
        setting(bot, "hidden", hidden, \.hidden)
    }

    /// Whether the bot may see and use the computer's screen.
    public func setComputer(_ bot: Bot, _ computer: Bool) {
        setting(bot, "computer", computer, \.computer)
    }

    /// Whether the bot uses the memory all bots share.
    public func setSharedMemory(_ bot: Bot, _ shared: Bool) {
        setting(bot, "sharedMemory", Bool?.some(shared), \.sharedMemory)
    }

    /// Whether the bot's harness keeps its own memory on beside Kith's.
    public func setHarnessMemory(_ bot: Bot, _ on: Bool) {
        setting(bot, "harnessMemory", Bool?.some(on), \.harnessMemory)
    }

    /// Saves the user's version of a handoff that hasn't been sent. Whether it did.
    public func editHandoff(_ entry: Entry, text: String) async -> Bool {
        do {
            try await withLink(replay: true) { try await $0.editHandoff(entryId: entry.id, text: text) }
            return true
        } catch {
            lastError = error.localizedDescription
            return false
        }
    }

    /// Splits a topic off at this message. The host's reason when it refuses; nil when it did.
    public func makeTopic(_ entry: Entry, title: String) async -> String? {
        await topicCall(replay: false) { try await $0.makeTopic(botId: entry.botId, entryId: entry.id, title: title) }
    }

    /// Changes a topic's title. The host's reason when it refuses; nil when it did.
    public func renameTopic(_ entry: Entry, title: String) async -> String? {
        await topicCall { try await $0.renameTopic(botId: entry.botId, entryId: entry.id, title: title) }
    }

    /// Puts a topic's messages back in the chat.
    public func unfoldTopic(_ entry: Entry) {
        Task {
            if let message = await topicCall({ try await $0.unfoldTopic(botId: entry.botId, entryId: entry.id) }) { lastError = message }
        }
    }

    // A repeated makeTopic would only be refused as "already starts a topic", so it isn't replayed.
    private func topicCall(replay: Bool = true, _ call: @MainActor (HostClient) async throws -> Void) async -> String? {
        do {
            try await withLink(replay: replay, call)
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    /// Carries on with the bot's current conversation instead of the handoff.
    public func keepConversation(_ entry: Entry) {
        guard answering[entry.id] == nil else { return }
        Motion.animate { answering[entry.id] = "handoff" }
        Task {
            do {
                try await withLink(replay: true) { try await $0.keepConversation(entryId: entry.id) }
            } catch {
                lastError = error.localizedDescription
            }
            Motion.animate { answering[entry.id] = nil }
        }
    }

    // MARK: roster order

    /// Puts the roster in `ids` order (pinned bots still sort first) and sends it; the host
    /// syncs it to every device.
    public func reorder(_ ids: [String]) {
        let before = ids.reduce(into: [String: Int]()) { $0[$1] = bots[$1]?.position }
        for (position, id) in ids.enumerated() { bots[id]?.position = position }
        perform(replay: true, rollback: { [weak self] in
            for (id, position) in before { self?.bots[id]?.position = position }
        }) { try await $0.reorderBots(ids) }
    }

    /// One place up (-1) or down (+1) among bots with the same pin state (VoiceOver).
    public func move(_ botId: String, by offset: Int) {
        var ids = roster.map(\.id)
        guard let i = ids.firstIndex(of: botId), ids.indices.contains(i + offset),
              bots[ids[i + offset]]?.pinned == bots[botId]?.pinned else { return }
        ids.swapAt(i, i + offset)
        reorder(ids)
    }

    public func delete(_ bot: Bot) {
        let kept = entries[bot.id]
        removeComposerDrafts(for: bot.id)
        bots[bot.id] = nil
        entries[bot.id] = nil
        perform(replay: true, rollback: { [weak self] in
            self?.bots[bot.id] = bot
            if let kept { self?.entries[bot.id] = kept }
        }) { try await $0.deleteBot(bot.id) }
    }

    /// Creates a group chat (or opens the one these bots already share, when there is no `requestId`) and selects it.
    public func createGroup(name: String, description: String = "", members: [String], labels: [String] = [], requestId: String? = nil) async throws -> Bot {
        let group = try await ready().createGroup(GroupDraft(name: name, description: description, members: members, labels: labels.isEmpty ? nil : labels, requestId: requestId))
        bots[group.id] = group
        selection = group.id
        return group
    }

    public func updateGroup(_ draft: GroupDraft) async throws {
        let group = try await ready().updateGroup(draft)
        bots[group.id] = group
    }

    /// A background load failed: log it, and tell the person unless the view just went away (a cancelled task isn't an error).
    private func reportLoadFailure(_ what: String, _ error: Error) {
        log.error("\(what) failed: \(error.localizedDescription)")
        if !Task.isCancelled, !error.isCancellation { lastError = error.localizedDescription }
    }

    /// Pages in a thread's replies (the stream only carries recent entries).
    public func loadThread(_ botId: String, root: String) async {
        guard let client else { return }
        let page: (entries: [Entry], folder: PlaceFolder?)
        do {
            page = try await client.threadPage(botId: botId, rootId: root)
        } catch {
            reportLoadFailure("thread load", error)
            return
        }
        for e in page.entries { upsert(e) }
        if let folder = page.folder { threadFolders[Self.threadFolderKey(botId, root)] = folder }
    }

    /// The bot-to-bot notices between a chat and a peer. Never `upsert`ed: old notices in the
    /// mirror would break `loadOlder`, which pages from the oldest loaded `seq`.
    public func botConversation(_ botId: String, peer: String) async throws -> [Entry] {
        try await ready().botConversation(botId: botId, peerId: peer)
    }

    public func save(_ draft: BotDraft) async throws -> Bot {
        let client = try await ready()
        // The host makes no host-native bot any more: a new agent is `newKithAgent`, a new room is `createGroup`.
        guard draft.id != nil else { throw HostError.http(400, "Make an agent with New agent") }
        // A kith agent's engine, model and tools are kith's: never send them as changes.
        let draft = draft.id.flatMap { bots[$0] }.map { draft.keepingKithOwned(from: $0) } ?? draft
        let bot = try await client.updateBot(draft)
        bots[bot.id] = bot
        return bot
    }

    /// Makes a kith agent and returns its bot: the host's answer, or the roster's once it has it (the host syncs the
    /// roster itself, so this waits a few seconds at most). Nil when none came (its engine isn't one the host runs).
    public func newKithAgent(_ form: NewAgent.Form) async throws -> (agent: String, bot: Bot?) {
        let client = try await ready()
        let answer = try await client.newKithAgent(form.params)
        if let bot = answer.bot { bots[bot.id] = bot }
        if let bot = answer.bot ?? bots[answer.botId ?? ""] { return (answer.agent, bot) }
        return (answer.agent, await waitForAgentBot(answer.agent))
    }

    /// The roster's bot for kith agent `agent`, asking the host to look now and waiting a few seconds for its event.
    public func waitForAgentBot(_ agent: String) async -> Bot? {
        let find = { self.bots.values.first { $0.hqAgent == agent && !$0.isGroup } }
        if let client = try? await ready() { _ = try? await client.call("syncHqBots", Empty(), timeout: 60) as Empty }
        for _ in 0..<10 {
            if let bot = find() { return bot }
            try? await Task.sleep(for: .milliseconds(500))
        }
        return find()
    }

    /// Where a flagged row's export bundle landed.
    public func exportHostBot(_ botId: String) async throws -> String {
        try await ready().exportHostBot(botId: botId)
    }

    public func listDirs(_ path: String?, showHidden: Bool = false) async throws -> DirListing {
        try await ready().listDirs(path, showHidden: showHidden)
    }

    public func refreshUsage() async {
        guard !retired, let client else { return }
        do {
            let u = try await client.usage(refresh: true)
            if !Task.isCancelled { setUsage(u) }
        } catch {
            reportLoadFailure("usage refresh", error)
        }
    }

    /// Reads where the group's conversation stands: on opening the room and after every reconnect, so a run that
    /// started or ended while the app was away is drawn. An older host answers without one: nothing changes.
    public func refreshConversation(_ botId: String) async {
        guard !retired, bots[botId]?.isGroup == true, let client = live else { return }
        guard let page = try? await client.historyPage(botId: botId, beforeSeq: Int64.max, limit: 1),
              let conversation = page.conversation, !retired else { return }
        roomConversations.note(conversation, newest: true)
    }

    public func loadOlder(_ botId: String) async {
        guard let client, !historyComplete.contains(botId) else { return }
        let first = Self.oldestWindowSeq(allEntries(botId)) ?? Int64.max
        let older: [Entry]
        do {
            older = try await client.history(botId: botId, beforeSeq: first, limit: 100)
        } catch {
            reportLoadFailure("older messages", error)
            return
        }
        if older.count < 100 { historyComplete.insert(botId) }
        for e in older { upsert(e) }
    }

    /// Where the main chat held is unbroken from: its oldest synced entry, leaving out the roots of threads whose
    /// replies are held. A catch-up brings such a root however far back it is (a task card with fresh replies), and
    /// paging from it would skip every message between it and the window for good. Only roots held: the oldest.
    /// The overlap paging may fetch again is harmless (`upsert` goes by id).
    /// `upTo`: only main-chat entries synced at that rev count.
    static func oldestWindowSeq(_ all: [Entry], upTo rev: Int64 = .max) -> Int64? {
        let roots = Set(all.compactMap(\.threadId))
        let main = all.filter { $0.threadId == nil && $0.seq > 0 && $0.seq != .max && $0.rev <= rev }
        return (main.filter { !roots.contains($0.id) }.map(\.seq).min()) ?? main.map(\.seq).min()
    }
}
