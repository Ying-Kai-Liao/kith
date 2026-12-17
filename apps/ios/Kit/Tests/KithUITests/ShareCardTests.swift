import Foundation
import KithKit
import Testing
@testable import KithUI

private final class Cloud: PersonChatCloud, @unchecked Sendable {
    var contacts: [Contact]
    var inbox: [PcInboxItem] = []
    var sent: [PcSend] = []
    init(contacts: [Contact]) { self.contacts = contacts }
    func listContacts() async throws -> [Contact] { contacts }
    func setContactMute(_ contactId: String, muted: Bool) async throws -> Contact { contacts.first { $0.contactId == contactId }! }
    func sendPersonChat(_ contactId: String, _ message: PcSend) async throws -> PcSent {
        sent.append(message)
        return PcSent(status: sent.filter { $0.msgId == message.msgId }.count > 1 ? .duplicate : .ok, msgId: message.msgId)
    }
    func pcInbox(after: String?) async throws -> PcInbox {
        let page = inbox
        inbox = []
        return PcInbox(messages: page)
    }
    func pcAck(_ msgIds: [String]) async throws {}
    func endContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged { ContactChanged(status: .ok, epoch: 1, live: false) }
    func undoEndContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged { ContactChanged(status: .ok, epoch: 2, live: true) }
}

/// Opens a row as the body the test put under its `ct`, and seals the share events it is asked to into the ct.
private struct Sealer: PersonChatSealer {
    var userId: String
    var bodies: [String: PersonChatBody] = [:]
    var hasBoxKey: Bool { true }
    func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory) throws -> PcSend {
        PcSend(msgId: msgId, epoch: epoch, ct: text, sig: "s", recipients: [])
    }
    func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory,
              share: HostContract.ShareSystemEvent) throws -> PcSend {
        PcSend(msgId: msgId, epoch: epoch, ct: "\(share.event.rawValue):\(share.card ?? "")", sig: "s", recipients: [])
    }
    func open(_ item: PcInboxItem, directory: ContactDirectory?) throws -> PersonChatBody {
        guard let body = bodies[item.ct] else { return PersonChatBody(text: item.ct, ts: item.createdAt) }
        return body
    }
}

private final class Counter: @unchecked Sendable {
    private let lock = NSLock()
    private var n = 0
    func next() -> Int { lock.lock(); defer { lock.unlock() }; n += 1; return n }
}

private final class Disk: PersonChatDisk, @unchecked Sendable {
    var saved = PersonChatSnapshot()
    func load() -> PersonChatSnapshot { saved }
    func save(_ snapshot: PersonChatSnapshot) throws { saved = snapshot }
}

/// A host that is down until `up`, and answers a share with the card its request id makes.
private final class Mac: PersonChatHost, @unchecked Sendable {
    var up = false
    /// Answers every share with this refusal.
    var refuse: Error?
    var unrevoked: [String] = []
    var calls: [(agents: [HostContract.ShareAgentItem], requestId: String)] = []
    func unrevokePerson(userId: String) async throws { unrevoked.append(userId) }
    func send(contactId: String, text: String, msgId: String) async throws {}
    func agents(contactId: String) async throws -> [HostContract.PersonChatAgent] { [] }
    func setLevel(contactId: String, agent: String, level: String) async throws -> [HostContract.PersonChatAgent] { [] }
    func remove(contactId: String, agent: String) async throws -> [HostContract.PersonChatAgent] { [] }
    func shareAgent(userId: String, agents: [HostContract.ShareAgentItem], requestId: String) async throws -> HostContract.ShareAgentResult {
        calls.append((agents, requestId))
        if let refuse { throw refuse }
        if !up { throw URLError(.notConnectedToInternet) }
        return HostContract.ShareAgentResult(personId: "p1", card: "sc_" + requestId.prefix(22), sent: true)
    }
}

private let owner = "user_kai"
private let other = "user_ben"
private let mac = DirectoryComputer(userId: owner, computerId: "cmp_1", signKey: "key_mac", boxKey: "b")
private let phone = DirectoryDevice(userId: owner, key: "key_phone", boxKey: "b", boxSig: "s", platform: "ios", name: "iPhone", addedAt: 1)
private let mac2 = DirectoryComputer(userId: owner, computerId: "cmp_2", signKey: "key_mac2", boxKey: "b")
private let benComputer = DirectoryComputer(userId: other, computerId: "cmp_ben", signKey: "key_ben", boxKey: "b")
private let directory = ContactDirectory(devices: [phone], computers: [mac, mac2, benComputer])

/// The chat on the owner's phone (`ownerSide`) or on the other account's.
private func contact(ownerSide: Bool) -> Contact {
    Contact(contactId: "ct_1", other: ContactPerson(userId: ownerSide ? other : owner, name: ownerSide ? "Ben" : "Kai"),
            role: ownerSide ? .inviter : .invitee, epoch: 1, base: 1, live: true, directory: directory)
}

private func row(_ id: String, from: String, key: String, at: Int64 = 1_000) -> PcInboxItem {
    PcInboxItem(msgId: id, contactId: "ct_1", epoch: 1, senderUserId: from, senderKey: key, ct: id, sig: "", epk: "", wrap: "", recipientsHash: "", createdAt: at)
}

private func body(_ event: HostContract.ShareEvent, of user: String = owner, card: String = "sc_abc", agents: [HostContract.ShareEventAgent]? = nil,
                  token: String? = nil, inviteId: String? = nil) -> PersonChatBody {
    PersonChatBody(text: "fallback \(event.rawValue)", ts: 1,
                   share: HostContract.ShareSystemEvent(event: event, ofUser: user, card: card, agents: agents, computerId: "cmp_1", inviteId: inviteId,
                                                        token: token, expiresAt: nil))
}

private let ask = HostContract.ShareEventAgent(agent: "designer", name: "Designer", level: .ask, line: "Layouts, colours and type")

@MainActor
private func make(ownerSide: Bool, bodies: [String: PersonChatBody] = [:], pause: @escaping @Sendable (Duration) async -> Void = { _ in }) -> (PersonChatStore, Cloud) {
    let cloud = Cloud(contacts: [contact(ownerSide: ownerSide)])
    var sealer = Sealer(userId: ownerSide ? owner : other)
    sealer.bodies = bodies
    let msgs = Counter()
    let store = PersonChatStore(cloud: cloud, sealer: sealer, disk: Disk(), now: { Date(timeIntervalSince1970: 100) },
                                newMsgId: { "pm_\(msgs.next())" }, pause: pause)
    let requests = Counter()
    store.newRequestId = { "req\(requests.next())_xxxxxxxxxxxxxxxxxxxxxxxx" }
    return (store, cloud)
}

@MainActor private func items(_ store: PersonChatStore) -> [PersonChatItem] { store.items("ct_1") }

// MARK: outbox

@Test @MainActor func aShareWaitsForTheMacAndEveryRetryKeepsItsRequestId() async {
    let (store, _) = make(ownerSide: true)
    await store.loadContacts()
    let macHost = Mac()
    let agents = [ShareOutboxRow.Agent(agent: "designer", name: "Designer", level: .ask)]
    #expect(await store.share(agents, with: "ct_1", host: macHost))
    // The Mac is off: the row stays, and a second tap with the same agents is the same share.
    #expect(await store.share(agents, with: "ct_1", host: macHost))
    #expect(store.outbox("ct_1").count == 1)
    let id = store.outbox("ct_1")[0].requestId
    #expect(macHost.calls.map(\.requestId) == [id, id])
    // The Mac is back: a reconnect sends the same row once, and it clears.
    macHost.up = true
    store.shareHost = { _ in .found(macHost) }
    await store.flushShareOutbox()
    #expect(macHost.calls.map(\.requestId) == [id, id, id])
    #expect(store.outbox("ct_1").isEmpty)
    // Another reconnect finds nothing to send, and the card is one line.
    await store.flushShareOutbox()
    #expect(macHost.calls.count == 3)
    #expect(items(store).filter { $0.kind == .shareCard }.count == 1)
    #expect(items(store).first?.share?.ownerSide == true)
}

@Test @MainActor func aWaitingShareIsRetriedUntilTheMacIsFoundAndSentOnceWithItsRequestId() async {
    let macHost = Mac()
    macHost.up = true
    let waits = Counter()
    // The store is made below; the pause makes the Mac findable on the third wait, as a connection coming back would.
    let box = Box()
    let (store, _) = make(ownerSide: true, pause: { _ in
        if waits.next() == 3 { box.available = true }
    })
    await store.loadContacts()
    store.shareHost = { _ in box.available ? .found(macHost) : .missing(reason: nil) }
    let agents = [ShareOutboxRow.Agent(agent: "designer", name: "Designer", level: .ask)]
    #expect(await store.share(agents, with: "ct_1"))
    let id = store.outbox("ct_1")[0].requestId
    #expect(macHost.calls.isEmpty)
    await store.retryShareOutbox()
    #expect(macHost.calls.map(\.requestId) == [id])
    #expect(store.outbox("ct_1").isEmpty)
    #expect(!store.hasWaitingShares)
}

@Test @MainActor func aWaitingCardSaysWhyOnlyWhenAComputerIsOnAndNeverBlamesAMacThatIsOn() async {
    let (store, _) = make(ownerSide: true)
    await store.loadContacts()
    let agents = [ShareOutboxRow.Agent(agent: "designer", name: "Designer", level: .ask)]
    // No owned Mac is on: the old line, no reason.
    store.shareHost = { _ in .missing(reason: nil) }
    #expect(await store.share(agents, with: "ct_1"))
    #expect(store.outbox("ct_1")[0].reason == nil)
    #expect(store.outbox("ct_1")[0].waitingLine(sending: false) == "Sends when your Mac is on")
    #expect(store.outbox("ct_1")[0].waitingLine(sending: true) == "Sending…")
    // The call to a Mac that is on failed: the row says it didn't answer.
    store.shareHost = { _ in .missing(reason: "noAnswer") }
    await store.flushShareOutbox()
    #expect(store.outbox("ct_1")[0].reason == "noAnswer")
    #expect(store.outbox("ct_1")[0].waitingLine(sending: false) == "Your Mac didn't answer · trying again")
    // Every Mac answered and none lists the person: another code, another line.
    store.shareHost = { _ in .missing(reason: "notOnMac") }
    await store.flushShareOutbox()
    #expect(store.outbox("ct_1")[0].reason == "notOnMac")
    #expect(store.outbox("ct_1")[0].waitingLine(sending: false) == "Sends once this chat is on your Mac")
    var r = store.outbox("ct_1")[0]
    for (code, line) in [("offline", "Sends when you're back online"), ("connecting", "Connecting to your Mac…"), ("dropped", "Couldn't reach your Mac · trying again"), ("future", "Couldn't reach your Mac · trying again")] {
        r.reason = code
        #expect(r.waitingLine(sending: false) == line)
    }
    // The reason goes with the row once the share is sent.
    let macHost = Mac()
    macHost.up = true
    store.shareHost = { _ in .found(macHost) }
    await store.flushShareOutbox()
    #expect(store.outbox("ct_1").isEmpty)
}

@Test @MainActor func aHostThatIsFoundButDropsTheCallGivesTheRowAReasonThatIsKept() async throws {
    let (store, _) = make(ownerSide: true)
    await store.loadContacts()
    let macHost = Mac()
    macHost.refuse = HostError.unreachable
    store.shareHost = { _ in .found(macHost) }
    let agents = [ShareOutboxRow.Agent(agent: "designer", name: "Designer", level: .ask)]
    #expect(await store.share(agents, with: "ct_1"))
    #expect(store.outbox("ct_1")[0].reason == "dropped")
    // The relay saying the computer is off is the true "Mac is off".
    macHost.refuse = HostError.computerOffline(lastSeen: nil)
    await store.flushShareOutbox()
    #expect(store.outbox("ct_1")[0].reason == nil)
    // A row saved before `reason` existed still opens.
    let old = Data(#"{"requestId":"r","contactId":"ct_1","userId":"u","agents":[],"at":1}"#.utf8)
    #expect(try JSONDecoder().decode(ShareOutboxRow.self, from: old).reason == nil)
    // Back up: it is sent and the row is gone.
    macHost.refuse = nil
    macHost.up = true
    await store.flushShareOutbox()
    #expect(store.outbox("ct_1").isEmpty)
}

@Test @MainActor func aShareTheMacRefusedAsRemovedIsNotRetriedInALoop() async {
    let macHost = Mac()
    macHost.refuse = HostError.http(403, "You removed this person")
    let (store, _) = make(ownerSide: true, pause: { _ in Issue.record("looped on a removed row") })
    await store.loadContacts()
    let agents = [ShareOutboxRow.Agent(agent: "designer", name: "Designer", level: .ask)]
    _ = await store.share(agents, with: "ct_1", host: macHost)
    #expect(store.outbox("ct_1").first?.removedByYou == true)
    #expect(!store.hasWaitingShares)
    await store.retryShareOutbox()
    #expect(macHost.calls.count == 1)
}

private final class Box: @unchecked Sendable { var available = false }

@Test @MainActor func aShareToAnEndedContactIsNotQueued() async {
    var ended = contact(ownerSide: true)
    ended.live = false
    let cloud = Cloud(contacts: [ended])
    let store = PersonChatStore(cloud: cloud, sealer: Sealer(userId: owner), disk: Disk(), pause: { _ in })
    await store.loadContacts()
    #expect(await store.share([.init(agent: "designer", name: "Designer", level: .ask)], with: "ct_1", host: Mac()) == false)
    #expect(store.outbox("ct_1").isEmpty)
}

// MARK: trust

@Test @MainActor func aCardIsBelievedOnlyFromTheOwnersComputer() async {
    let shared = body(.agentShared, agents: [ask], token: "tok", inviteId: "inv_1")
    let (store, cloud) = make(ownerSide: false, bodies: ["fromMac": shared, "fromPhone": shared])
    await store.loadContacts()
    // The owner's computer: a card.
    cloud.inbox = [row("fromMac", from: owner, key: "key_mac")]
    await store.collect()
    #expect(items(store).map(\.kind) == [.shareCard])
    #expect(items(store)[0].share?.token == "tok")
    #expect(items(store)[0].share?.ownerSide == false)
    // The owner's phone says the same thing: only its text shows, with no token to join with.
    let (phoneStore, phoneCloud) = make(ownerSide: false, bodies: ["fromPhone": shared])
    await phoneStore.loadContacts()
    phoneCloud.inbox = [row("fromPhone", from: owner, key: "key_phone")]
    await phoneStore.collect()
    #expect(items(phoneStore).map(\.kind) == [.theirs])
    #expect(items(phoneStore)[0].text == "fallback agentShared")
}

@Test @MainActor func aCardOfAnotherAccountIsOnlyText() async {
    // Kai's computer's key, but the body speaks for someone else: ofUser isn't the sealing account.
    let forged = body(.agentShared, of: "user_eve", agents: [ask], token: "tok")
    let (store, cloud) = make(ownerSide: false, bodies: ["forged": forged])
    await store.loadContacts()
    cloud.inbox = [row("forged", from: owner, key: "key_mac")]
    await store.collect()
    #expect(items(store).map(\.kind) == [.theirs])
    // And a computer of a third account isn't the owner's.
    let (second, secondCloud) = make(ownerSide: false, bodies: ["x": body(.agentShared, of: "user_eve", agents: [ask])])
    await second.loadContacts()
    secondCloud.inbox = [row("x", from: "user_eve", key: "key_mac")]
    await second.collect()
    #expect(items(second).map(\.kind) == [.theirs])
}

@Test @MainActor func openedIsBelievedOnlyFromTheOtherAccount() async {
    let shared = body(.agentShared, agents: [ask])
    let opened = body(.shareOpened, of: other)
    // The other account opened it: the owner's card says so.
    let (store, cloud) = make(ownerSide: true, bodies: ["shared": shared, "opened": opened])
    await store.loadContacts()
    cloud.inbox = [row("shared", from: owner, key: "key_mac", at: 1_000), row("opened", from: other, key: "key_dev", at: 2_000)]
    await store.collect()
    #expect(items(store).count == 1)
    #expect(items(store)[0].share?.openedAt == 2_000)
    // The owner's own phone can't open it for the other account: that is plain text.
    let (forged, forgedCloud) = make(ownerSide: true, bodies: ["shared": shared, "opened": body(.shareOpened, of: owner)])
    await forged.loadContacts()
    forgedCloud.inbox = [row("shared", from: owner, key: "key_mac", at: 1_000), row("opened", from: owner, key: "key_phone", at: 2_000)]
    await forged.collect()
    #expect(items(forged).filter { $0.kind == .shareCard }.first?.share?.openedAt == nil)
}

// MARK: lines

@Test @MainActor func aLevelChangeUpdatesTheCardAndAnOlderOneArrivingLateDoesNot() async {
    let work = HostContract.ShareEventAgent(agent: "designer", name: "Designer", level: .work)
    let (store, cloud) = make(ownerSide: false, bodies: [
        "shared": body(.agentShared, agents: [ask], token: "tok"),
        "changed": body(.shareChanged, agents: [work]),
        "older": body(.shareChanged, agents: [ask]),
    ])
    await store.loadContacts()
    cloud.inbox = [row("shared", from: owner, key: "key_mac", at: 1_000), row("changed", from: owner, key: "key_mac", at: 3_000),
                   row("older", from: owner, key: "key_mac", at: 2_000)]
    await store.collect()
    #expect(items(store).count == 1)
    let card = items(store)[0].share
    #expect(card?.agents.map(\.level) == [.work])
    // The line from the card keeps its description.
    #expect(card?.agents.first?.line == "Layouts, colours and type")
}

@Test @MainActor func aCardThatArrivesTwiceOrAfterItsChangeIsOneLine() async {
    let work = HostContract.ShareEventAgent(agent: "designer", name: "Designer", level: .work)
    let (store, cloud) = make(ownerSide: false, bodies: [
        "a": body(.agentShared, agents: [ask], token: "tok"),
        "b": body(.agentShared, agents: [ask], token: "fresh"),
        "c": body(.shareChanged, agents: [work]),
    ])
    await store.loadContacts()
    // The change comes first, then the card twice (the second with a fresh invite after a reopen).
    cloud.inbox = [row("c", from: owner, key: "key_mac", at: 1_000), row("a", from: owner, key: "key_mac", at: 2_000)]
    await store.collect()
    cloud.inbox = [row("b", from: owner, key: "key_mac", at: 3_000)]
    await store.collect()
    #expect(items(store).count == 1)
    #expect(items(store)[0].share?.token == "fresh")
}

@Test @MainActor func stoppingShareGreysOutOnlyThoseAgents() async {
    let video = HostContract.ShareEventAgent(agent: "video", name: "Video", level: .ask)
    let (store, cloud) = make(ownerSide: false, bodies: [
        "a": body(.agentShared, agents: [ask, video]),
        "s": body(.shareStopped, agents: [ask]),
    ])
    await store.loadContacts()
    cloud.inbox = [row("a", from: owner, key: "key_mac", at: 1_000), row("s", from: owner, key: "key_mac", at: 2_000)]
    await store.collect()
    let card = items(store)[0].share
    #expect(card?.isStopped("designer") == true)
    #expect(card?.isStopped("video") == false)
    #expect(card?.allStopped == false)
}

@Test func theAccountRemovedLineShowsOnlyWhenEveryAgentOnTheReceiversCardIsStopped() {
    let video = HostContract.ShareEventAgent(agent: "video", name: "Video", level: .ask)
    var card = ShareCard(card: "sc_x", ownerSide: false, agents: [ask, video])
    #expect(!card.showsAccountRemovedLine)
    card.stoppedAgents = ["designer"]
    #expect(!card.showsAccountRemovedLine)
    card.stoppedAgents = ["designer", "video"]
    #expect(card.showsAccountRemovedLine)
    // The owner's own card says "You stopped sharing", never the guest's line.
    card.ownerSide = true
    #expect(!card.showsAccountRemovedLine)
}

@Test @MainActor func aRepeatedStopShowsTheAccountLineOnce() async {
    let (store, cloud) = make(ownerSide: false, bodies: [
        "a": body(.agentShared, agents: [ask]),
        "s": body(.shareStopped, agents: [ask]),
        "t": body(.shareStopped, agents: [ask]),
    ])
    await store.loadContacts()
    cloud.inbox = [row("a", from: owner, key: "key_mac", at: 1_000), row("s", from: owner, key: "key_mac", at: 2_000), row("t", from: owner, key: "key_mac", at: 3_000)]
    await store.collect()
    #expect(items(store).count == 1)
    #expect(items(store)[0].share?.stoppedAgents == ["designer"])
    #expect(items(store)[0].share?.showsAccountRemovedLine == true)
}

@Test @MainActor func anUnknownSystemEventShowsItsText() async {
    let (store, cloud) = make(ownerSide: false, bodies: ["u": body(.unknown)])
    await store.loadContacts()
    cloud.inbox = [row("u", from: owner, key: "key_mac")]
    await store.collect()
    #expect(items(store).map(\.kind) == [.theirs])
    #expect(items(store)[0].text == "fallback unknown")
}

// MARK: opening

@Test @MainActor func openingTellsTheOwnerOnce() async {
    let (store, cloud) = make(ownerSide: false, bodies: ["a": body(.agentShared, agents: [ask], token: "tok")])
    await store.loadContacts()
    cloud.inbox = [row("a", from: owner, key: "key_mac")]
    await store.collect()
    #expect(await store.markOpened("sc_abc", in: "ct_1"))
    // A second tap sends nothing more.
    #expect(await store.markOpened("sc_abc", in: "ct_1") == false)
    #expect(cloud.sent.map(\.ct) == ["shareOpened:sc_abc"])
    #expect(items(store)[0].share?.openedAt != nil)
}

@Test @MainActor func aReopenIsAskedAtMostOncePerMinute() async {
    let (store, cloud) = make(ownerSide: false, bodies: ["a": body(.agentShared, agents: [ask])])
    await store.loadContacts()
    cloud.inbox = [row("a", from: owner, key: "key_mac")]
    await store.collect()
    #expect(await store.askReopen("sc_abc", in: "ct_1"))
    #expect(await store.askReopen("sc_abc", in: "ct_1"))
    #expect(cloud.sent.map(\.ct) == ["shareReopen:sc_abc"])
}

// MARK: words

@Test func theSignedInLineKnowsAnAppleRelayAddress() {
    #expect(ShareWords.signedIn(email: "ben.r@icloud.com") == "Signed in as ben.r@icloud.com")
    #expect(ShareWords.signedIn(email: "x7@privaterelay.appleid.com") == "Signed in with Apple · email hidden")
    #expect(ShareWords.signedIn(email: nil) == nil)
    #expect(ShareWords.signedIn(email: " ") == nil)
}

@Test func cardNamesReadAsAList() {
    #expect(ShareWords.names(["Designer"]) == "Designer")
    #expect(ShareWords.names(["Designer", "Video"]) == "Designer and Video")
    #expect(ShareWords.names(["Designer", "Video", "Coder"]) == "Designer, Video and Coder")
}

@Test @MainActor func aCardNamingOneComputerSentByAnotherIsOnlyText() async {
    // The card names cmp_1, but cmp_2 of the same account sealed it.
    let (store, cloud) = make(ownerSide: false, bodies: ["a": body(.agentShared, agents: [ask], token: "tok")])
    await store.loadContacts()
    cloud.inbox = [row("a", from: owner, key: "key_mac2")]
    await store.collect()
    #expect(items(store).map(\.kind) == [.theirs])
    // A later stop from the other computer doesn't stop the card the right one made.
    let (second, secondCloud) = make(ownerSide: false, bodies: ["a": body(.agentShared, agents: [ask]), "s": body(.shareStopped, agents: [ask])])
    await second.loadContacts()
    secondCloud.inbox = [row("a", from: owner, key: "key_mac", at: 1_000), row("s", from: owner, key: "key_mac2", at: 2_000)]
    await second.collect()
    #expect(items(second).first?.share?.isStopped("designer") == false)
}

@Test @MainActor func aRefusalForARemovedPersonKeepsTheRowUntilAddBackAndResendsTheSameId() async {
    let (store, _) = make(ownerSide: true)
    await store.loadContacts()
    let macHost = Mac()
    macHost.refuse = HostError.http(409, "You removed Ben")
    let agents = [ShareOutboxRow.Agent(agent: "designer", name: "Designer", level: .ask)]
    await store.share(agents, with: "ct_1", host: macHost)
    #expect(store.outbox("ct_1").first?.removedByYou == true)
    #expect(store.error == nil)
    #expect(items(store).isEmpty)
    // A reconnect doesn't try a refused row again.
    store.shareHost = { _ in .found(macHost) }
    await store.flushShareOutbox()
    #expect(macHost.calls.count == 1)
    // Added back: the same request id goes again, and the row clears.
    let id = store.outbox("ct_1")[0].requestId
    macHost.refuse = nil
    macHost.up = true
    #expect(await store.addBack(agents, with: "ct_1", host: macHost))
    #expect(macHost.calls.map(\.requestId) == [id, id])
    #expect(store.outbox("ct_1").isEmpty)
    // The contact was live, so the Mac lifted its own row, and the cloud's undo wasn't needed.
    #expect(macHost.unrevoked == [other])
}

@Test @MainActor func addBackOfAnEndedContactUsesTheCloudUndoNotTheMac() async {
    var ended = contact(ownerSide: true)
    ended.live = false
    ended.endedBy = .me
    ended.mayUndo = true
    let cloud = Cloud(contacts: [ended])
    let store = PersonChatStore(cloud: cloud, sealer: Sealer(userId: owner), disk: Disk(), pause: { _ in })
    store.newRequestId = { "reqE_xxxxxxxxxxxxxxxxxxxxxxxx" }
    await store.loadContacts()
    let macHost = Mac()
    macHost.up = true
    // The undo brings the contact back live in the cloud's next answer.
    var back = ended
    back.live = true
    back.epoch = 2
    cloud.contacts = [back]
    #expect(await store.addBack([.init(agent: "designer", name: "Designer", level: .ask)], with: "ct_1", host: macHost))
    #expect(macHost.unrevoked.isEmpty)
    #expect(macHost.calls.count == 1)
}

@Test @MainActor func aSecondRefusalAfterAddBackKeepsTheRowAndDoesNotLoop() async {
    let (store, _) = make(ownerSide: true)
    await store.loadContacts()
    let macHost = Mac()
    macHost.refuse = HostError.http(400, "You removed Ben. Undo to share again.")
    let agents = [ShareOutboxRow.Agent(agent: "designer", name: "Designer", level: .ask)]
    await store.share(agents, with: "ct_1", host: macHost)
    #expect(await store.addBack(agents, with: "ct_1", host: macHost))
    #expect(store.outbox("ct_1").first?.removedByYou == true)
    #expect(macHost.calls.count == 2)
}

@Test @MainActor func theOtherAccountCantTakeOverACardByNamingItsId() async {
    // Ben's own computer sends an agentShared with Kai's card id, backdated by its body, naming its own computer and token.
    var forged = body(.agentShared, of: other, agents: [ask], token: "evil")
    forged.ts = 0
    forged.share?.computerId = "cmp_ben"
    let real = body(.agentShared, agents: [ask], token: "tok", inviteId: "inv_1")
    let stop = body(.shareStopped, agents: [ask])
    let (store, cloud) = make(ownerSide: true, bodies: ["real": real, "forged": forged, "stop": stop])
    await store.loadContacts()
    cloud.inbox = [row("real", from: owner, key: "key_mac", at: 2_000), row("forged", from: other, key: "key_ben", at: 3_000)]
    await store.collect()
    let card = items(store).first { $0.kind == .shareCard }?.share
    #expect(card?.token == "tok")
    #expect(card?.computerId == "cmp_1")
    #expect(card?.ownerUserId == owner)
    // The owner's own later stop still lands.
    cloud.inbox = [row("stop", from: owner, key: "key_mac", at: 4_000)]
    await store.collect()
    #expect(items(store).first { $0.kind == .shareCard }?.share?.isStopped("designer") == true)
}

@Test @MainActor func aResendNamingAnotherComputerOfTheOwnerIsNotTaken() async {
    // Same account, but the card was made by cmp_1: a re-send from cmp_2 naming cmp_2 doesn't change its token.
    var other2 = body(.agentShared, agents: [ask], token: "swap")
    other2.share?.computerId = "cmp_2"
    let (store, cloud) = make(ownerSide: false, bodies: ["a": body(.agentShared, agents: [ask], token: "tok"), "b": other2])
    await store.loadContacts()
    cloud.inbox = [row("a", from: owner, key: "key_mac", at: 1_000), row("b", from: owner, key: "key_mac2", at: 2_000)]
    await store.collect()
    #expect(items(store).first { $0.kind == .shareCard }?.share?.token == "tok")
}

// MARK: finding the Mac that takes a share

private struct Boom: Error {}

private func candidate(_ host: Mac, connecting: Bool = false, ids: [String]?, asked: Counter? = nil) -> ShareHostCandidate {
    ShareHostCandidate(host: host, connecting: connecting) {
        _ = asked?.next()
        guard let ids else { throw Boom() }
        return ids
    }
}

private func outcome(_ o: ShareHostOutcome) -> (found: Bool, reason: String?, host: Mac?) {
    switch o {
    case .found(let host): return (true, nil, host as? Mac)
    case .missing(let reason): return (false, reason, nil)
    }
}

@Test @MainActor func oneOwnedComputerTakesTheShareWithoutAskingItsChatList() async {
    let asked = Counter()
    let r = outcome(await ShareHostLookup.resolve([candidate(Mac(), ids: nil, asked: asked)], contactId: "ct_1"))
    #expect(r.found)
    #expect(asked.next() == 1)
}

@Test @MainActor func severalComputersPickTheOneThatListsTheContactAndTellAFailedCallFromAMissingContact() async {
    let a = Mac(), b = Mac()
    // Only the second lists it.
    let found = await ShareHostLookup.resolve([candidate(a, ids: ["ct_9"]), candidate(b, ids: ["ct_1"])], contactId: "ct_1")
    #expect(outcome(found).found)
    #expect(outcome(found).host === b)
    // The list call fails on one and answers without the contact on the other: the call failed.
    #expect(outcome(await ShareHostLookup.resolve([candidate(a, ids: nil), candidate(b, ids: [])], contactId: "ct_1")).reason == "noAnswer")
    // A failed list on one and the contact on the other still finds it.
    #expect(outcome(await ShareHostLookup.resolve([candidate(a, ids: nil), candidate(b, ids: ["ct_1"])], contactId: "ct_1")).found)
    // Every one answered and none lists it.
    #expect(outcome(await ShareHostLookup.resolve([candidate(a, ids: []), candidate(b, ids: [])], contactId: "ct_1")).reason == "notOnMac")
    // One still connecting, nothing failed.
    #expect(outcome(await ShareHostLookup.resolve([candidate(a, ids: []), candidate(b, connecting: true, ids: [])], contactId: "ct_1")).reason == "connecting")
    // No owned computer on.
    #expect(outcome(await ShareHostLookup.resolve([], contactId: "ct_1")).reason == nil)
}
