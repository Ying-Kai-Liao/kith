import CryptoKit
import KithKit
import Foundation

/// Sharing agents in a person chat: the cards that come in, the outbox of shares the Mac hasn't answered, and the
/// receiver's `shareOpened` and `shareReopen` (design 2026-12-06-people-share 4.1 to 4.4).
extension PersonChatStore {
    // MARK: reading

    /// The card with this id in the chat, if it is there.
    public func card(_ card: String, in contactId: String) -> ShareCard? {
        state(contactId).items.first { $0.id == ShareCard.itemId(card) }?.share
    }

    /// A share is being sent to the Mac now (its card reads "Sending…" and not "Sends when your Mac is on").
    public func isSendingShare(_ requestId: String) -> Bool { shareSending.contains(requestId) }

    /// Shares waiting for the owner's Mac, oldest first.
    public func outbox(_ contactId: String) -> [ShareOutboxRow] { state(contactId).outbox ?? [] }

    /// Whether a share to this person was made or is waiting: until then the share sheet says who they signed in as.
    public func hasShared(_ contactId: String) -> Bool {
        !outbox(contactId).isEmpty || state(contactId).items.contains { $0.share?.ownerSide == true }
    }

    /// The day the chat began on this phone ("Added 6 Dec"): the added-by line's time, nil for a chat older than the lines.
    public func addedAt(_ contactId: String) -> Int64? {
        state(contactId).items.filter { $0.kind == .addedByMe || $0.kind == .contactAdded }.map(\.at).min()
    }

    // MARK: incoming

    /// Folds a sharing event into the chat. True when it was taken (a believed card event, or one that is never a line:
    /// a reopen asks the Mac and is nobody's to read); false leaves the message to show its text.
    func noteShare(_ event: HostContract.ShareSystemEvent, item: PcInboxItem, mine: Bool, directory: ContactDirectory?) -> Bool {
        let id = item.contactId
        if event.event == .shareReopen { return true }
        guard let card = event.card else { return false }
        if event.event == .shareOpened, mine {
            // This account's own other phone opened it: this phone's card is opened too, and there is nothing to show.
            guard event.ofUser == item.senderUserId else { return false }
            updateCard(card, in: id) { if !$0.ownerSide { $0.openedAt = $0.openedAt ?? item.createdAt } }
            return true
        }
        guard ShareCardTrust.believes(event, sender: item.senderUserId, senderKey: item.senderKey, directory: directory,
                                      otherUserId: contact(id)?.other.userId,
                                      knownComputerId: self.card(card, in: id)?.computerId) else { return false }
        // The card is its first sharer's: another account (or another computer) can't re-send, change or stop it by naming its id.
        let owner = event.event == .shareOpened ? sealer.userId : item.senderUserId
        if let known = self.card(card, in: id) {
            if let was = known.ownerUserId, was != owner { return false }
            if event.event == .agentShared, let computer = known.computerId, let named = event.computerId, computer != named { return false }
        }
        // Events are ordered by when the cloud queued them, never by the body's own `ts`, which its sender chooses.
        let at = item.createdAt
        defer { updateCard(card, in: id) { if $0.ownerUserId == nil { $0.ownerUserId = owner } } }
        switch event.event {
        case .agentShared:
            upsertCard(card, in: id, at: at, epoch: item.epoch, ownerSide: mine) { c in
                Self.merge(event.agents ?? [], into: &c, at: at)
                if let v = event.computerId { c.computerId = v }
                if let v = event.inviteId { c.inviteId = v }
                if let v = event.token { c.token = v }
                if let v = event.expiresAt { c.expiresAt = v }
            }
        case .shareChanged:
            upsertCard(card, in: id, at: at, epoch: item.epoch, ownerSide: mine) { Self.merge(event.agents ?? [], into: &$0, at: at) }
        case .shareStopped:
            upsertCard(card, in: id, at: at, epoch: item.epoch, ownerSide: mine) { c in
                for a in event.agents ?? [] where !c.agents.contains(where: { $0.agent == a.agent }) { c.agents.append(a) }
                let named = (event.agents ?? []).map(\.agent)
                for agent in named.isEmpty ? c.agents.map(\.agent) : named where !c.stoppedAgents.contains(agent) { c.stoppedAgents.append(agent) }
            }
        case .shareOpened:
            // Only the other account's say-so reaches here, so this phone is the owner's.
            upsertCard(card, in: id, at: at, epoch: item.epoch, ownerSide: true) { $0.openedAt = $0.openedAt ?? at }
        case .shareReopen, .contactAdded, .unknown:
            return false
        }
        return true
    }

    /// The newest `agents` win, by time; an older event arriving late leaves the levels alone. New agents are added.
    private static func merge(_ agents: [HostContract.ShareEventAgent], into card: inout ShareCard, at: Int64) {
        guard at >= card.changedAt else { return }
        card.changedAt = at
        for agent in agents {
            if let i = card.agents.firstIndex(where: { $0.agent == agent.agent }) {
                let old = card.agents[i]
                card.agents[i] = HostContract.ShareEventAgent(agent: agent.agent, name: agent.name.isEmpty ? old.name : agent.name,
                                                              level: agent.level, line: agent.line ?? old.line)
            } else {
                card.agents.append(agent)
            }
        }
    }

    /// One line per card id: a second copy of an event, or one that arrives before the card, lands on the same line.
    private func upsertCard(_ card: String, in contactId: String, at: Int64, epoch: Int64, ownerSide: Bool, _ change: (inout ShareCard) -> Void) {
        let id = ShareCard.itemId(card)
        if let i = state(contactId).items.firstIndex(where: { $0.id == id }) {
            mutate(contactId) { state in
                var value = state.items[i].share ?? ShareCard(card: card, ownerSide: ownerSide)
                change(&value)
                state.items[i].share = value
                state.items[i].at = min(state.items[i].at, at)
            }
        } else {
            var value = ShareCard(card: card, ownerSide: ownerSide)
            change(&value)
            add(PersonChatItem(id: id, contactId: contactId, kind: .shareCard, at: at, epoch: epoch, share: value))
        }
    }

    /// Changes a card already on the line; nothing if it isn't there.
    private func updateCard(_ card: String, in contactId: String, _ change: (inout ShareCard) -> Void) {
        let id = ShareCard.itemId(card)
        guard let i = state(contactId).items.firstIndex(where: { $0.id == id }) else { return }
        mutate(contactId) { state in
            guard var value = state.items[i].share else { return }
            change(&value)
            state.items[i].share = value
        }
    }

    // MARK: sharing (the owner)

    /// Shares agents with the contact: a row in the outbox first, then the Mac. Where the Mac can't be reached the row
    /// stays and the card reads "Sends when your Mac is on"; every retry carries the same `requestId`. A second tap with
    /// the same agents and levels while the first is waiting is the same share. Returns false when nothing was queued.
    @discardableResult
    public func share(_ agents: [ShareOutboxRow.Agent], with contactId: String, host: (any PersonChatHost)? = nil) async -> Bool {
        guard !agents.isEmpty, let contact = contact(contactId), contact.live else { return false }
        error = nil
        let key = Self.shareKey(agents)
        let row: ShareOutboxRow
        if let waiting = outbox(contactId).first(where: { Self.shareKey($0.agents) == key }) {
            row = waiting
        } else {
            row = ShareOutboxRow(requestId: newRequestId(), contactId: contactId, userId: contact.other.userId, agents: agents, at: nowMs)
            mutate(contactId) { $0.outbox = ($0.outbox ?? []) + [row] }
            persist()
        }
        await send(row, host: host)
        return true
    }

    private static func shareKey(_ agents: [ShareOutboxRow.Agent]) -> [String] {
        agents.map { "\($0.agent)/\($0.level.rawValue)" }.sorted()
    }

    /// The Mac is reachable again (or the app came back): every waiting share is sent, with the id it already has.
    public func flushShareOutbox() async {
        for (_, state) in snapshot.contacts {
            for row in state.outbox ?? [] where !row.removedByYou { await send(row, host: nil) }
        }
    }

    /// Whether a share is still waiting to be sent: a row the Mac's removal refusal hasn't stopped (that one waits for add back).
    public var hasWaitingShares: Bool {
        snapshot.contacts.values.contains { ($0.outbox ?? []).contains { !$0.removedByYou } }
    }

    /// Keeps trying the waiting shares until none is left or the caller's task is cancelled (its screen went away): after
    /// 2s, 4s, 8s ... up to a minute between tries, with no cap on tries. Every try is `flushShareOutbox`, so each row keeps
    /// its `requestId` and `shareSending` stops two tries running at once. A single flush at connect or foreground isn't
    /// enough: the connection or the Mac's chat list may not be answering yet at that moment, and nothing else would try again.
    public func retryShareOutbox() async {
        var wait = Duration.seconds(2)
        while hasWaitingShares {
            await pause(wait)
            // `pause` swallows its own cancellation, so look here.
            if Task.isCancelled { return }
            await flushShareOutbox()
            wait = min(wait * 2, .seconds(60))
        }
    }

    /// The Mac's refusal while this account's own removal of the person stands (package D). Matched by words until the code is fixed.
    static func isRemovedRefusal(_ error: Error) -> Bool {
        guard case let HostError.http(_, message) = error else { return false }
        let text = message.lowercased()
        return text.contains("you removed") || text.contains("contactremoved") || text.contains("person_removed")
    }

    /// Add back after a removal, then the same share again with the same request id. The card follows from the Mac.
    @discardableResult
    public func addBack(_ agents: [ShareOutboxRow.Agent], with contactId: String, host: (any PersonChatHost)? = nil) async -> Bool {
        if let contact = contact(contactId), !contact.live {
            // Ended: the cloud's undo.
            guard await undo(contactId) else { return false }
        } else if outbox(contactId).contains(where: \.removedByYou) {
            // Live, but the Mac's own removal still stands (a co-remove, or the other side added again): the Mac lifts it.
            var found = host
            if found == nil, case .found(let host)? = await shareHost?(contactId) { found = host }
            if found == nil { found = await hostFor?(contactId) }
            guard let found, let userId = contact(contactId)?.other.userId else { return false }
            do { try await found.unrevokePerson(userId: userId) } catch { return false }
        }
        mutate(contactId) { st in
            st.outbox = st.outbox?.map { var r = $0; r.refusal = nil; return r }
        }
        persist()
        if agents.isEmpty {
            for row in outbox(contactId) { await send(row, host: host) }
            return true
        }
        return await share(agents, with: contactId, host: host)
    }

    private func send(_ row: ShareOutboxRow, host given: (any PersonChatHost)?) async {
        guard !shareSending.contains(row.requestId) else { return }
        shareSending.insert(row.requestId)
        defer { shareSending.remove(row.requestId) }
        var found = given
        var why: String?
        if found == nil, let outcome = await shareHost?(row.contactId) {
            switch outcome {
            case .found(let host): found = host
            case .missing(let reason): why = reason
            }
        }
        if found == nil { found = await hostFor?(row.contactId) }
        // No computer now: the row stays, and so does the card that says so (or why a computer that is on wasn't used).
        guard let host = found else { return setReason(why, row) }
        do {
            let result = try await host.shareAgent(userId: row.userId, agents: row.items, requestId: row.requestId)
            // The answer clears the row, whether or not the card has reached the cloud yet (`sent`): the Mac keeps it.
            clear(row)
            let asked = row.agents.map { HostContract.ShareEventAgent(agent: $0.agent, name: $0.name, level: $0.level) }
            upsertCard(result.card, in: row.contactId, at: nowMs, epoch: contact(row.contactId)?.epoch ?? 0, ownerSide: true) { c in
                if c.agents.isEmpty { c.agents = asked }
            }
            persist()
        } catch let error as URLError where Self.isOffline(error) {
            setReason("offline", row)
        } catch let error as HostError where error.isTransient {
            // The relay saying the computer is off is the one true "Mac is off"; a dropped link is not.
            if case .computerOffline = error { setReason(nil, row) } else { setReason("dropped", row) }
        } catch where Self.isRemovedRefusal(error) {
            // Never a red error and never a card: the row stays, and its card says why.
            mutate(row.contactId) { st in
                if let i = st.outbox?.firstIndex(where: { $0.requestId == row.requestId }) { st.outbox?[i].refusal = "removed" }
            }
            persist()
        } catch {
            clear(row)
            persist()
            self.error = (error as? HostError)?.errorDescription ?? "Couldn't share that. Try again."
        }
    }

    /// Keeps why the last try didn't go on the row, so its card never says the Mac is off when it isn't.
    private func setReason(_ reason: String?, _ row: ShareOutboxRow) {
        mutate(row.contactId) { st in
            if let i = st.outbox?.firstIndex(where: { $0.requestId == row.requestId }) { st.outbox?[i].reason = reason }
        }
        persist()
    }

    private func clear(_ row: ShareOutboxRow) {
        mutate(row.contactId) { $0.outbox?.removeAll { $0.requestId == row.requestId } }
    }

    // MARK: opening (the other account)

    /// Tells the owner the card was opened, once: `shareOpened`, sealed to the contact. A second tap, or another call
    /// after it was sent, does nothing; if the send doesn't reach the cloud the next open tries again.
    @discardableResult
    public func markOpened(_ card: String, in contactId: String) async -> Bool {
        guard let value = self.card(card, in: contactId), !value.ownerSide, value.openedAt == nil else { return false }
        updateCard(card, in: contactId) { $0.openedAt = nowMs }
        persist()
        let names = ShareWords.names(value.agents.map(\.name))
        let sent = await sendEvent(HostContract.ShareSystemEvent(event: .shareOpened, ofUser: sealer.userId, card: card),
                                   text: names.isEmpty ? "Opened a shared agent" : "Opened \(names)", contactId: contactId, msgId: Self.eventId("opened", card))
        if !sent {
            updateCard(card, in: contactId) { $0.openedAt = nil }
            persist()
        }
        return sent
    }

    /// Asks the owner's Mac for a fresh invite for this card: `shareReopen`. At most once a minute per card here too.
    @discardableResult
    public func askReopen(_ card: String, in contactId: String) async -> Bool {
        guard let value = self.card(card, in: contactId), !value.ownerSide else { return false }
        if let asked = value.reopenAskedAt, nowMs - asked < 60_000 { return true }
        updateCard(card, in: contactId) { $0.reopenAskedAt = nowMs }
        persist()
        // A fresh id each time: the Mac answers each ask, at most once a minute.
        return await sendEvent(HostContract.ShareSystemEvent(event: .shareReopen, ofUser: sealer.userId, card: card),
                               text: "Asked to open a shared agent again", contactId: contactId, msgId: newMsgId())
    }

    /// `pm_` and 22 characters of sha256(kind + card): the same card opened twice is the cloud's `duplicate`.
    static func eventId(_ kind: String, _ card: String) -> String {
        let digest = SHA256.hash(data: Data("\(kind):\(card)".utf8))
        let text = Data(digest.prefix(16)).base64EncodedString().replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
        return "pm_" + text
    }

    /// Seals one sharing event to the contact and posts it, re-sealing when the cloud says the devices changed. True when
    /// the cloud has it.
    private func sendEvent(_ event: HostContract.ShareSystemEvent, text: String, contactId: String, msgId: String) async -> Bool {
        guard let contact = contact(contactId), contact.live else { return false }
        var epoch = contact.epoch
        var directory = contact.directory
        for _ in 0..<3 {
            guard let dir = directory else { return false }
            do {
                let message = try sealer.seal(text: text, ts: nowMs, contactId: contactId, epoch: epoch, msgId: msgId, directory: dir, share: event)
                let answer = try await cloud.sendPersonChat(contactId, message)
                switch answer.status {
                case .ok, .duplicate:
                    return true
                case .contactEnded, .unknown:
                    return false
                case .staleEpoch:
                    await loadContacts()
                    guard let fresh = self.contact(contactId), fresh.live else { return false }
                    (epoch, directory) = (fresh.epoch, fresh.directory)
                case .recipientsChanged:
                    directory = answer.directory
                }
            } catch {
                return false
            }
        }
        return false
    }
}
