import Foundation
import KithKit
import Testing
@testable import KithUI

/// Every call the store makes, in order, so a test can say what came first.
private final class Log: @unchecked Sendable {
    private let lock = NSLock()
    private var lines: [String] = []
    func add(_ line: String) { lock.lock(); lines.append(line); lock.unlock() }
    var all: [String] { lock.lock(); defer { lock.unlock() }; return lines }
}

private struct Down: Error {}

private final class Counter: @unchecked Sendable {
    private let lock = NSLock()
    private var n = 0
    func next() -> Int { lock.lock(); defer { lock.unlock() }; n += 1; return n }
}

private final class FakeCloud: PersonChatCloud, @unchecked Sendable {
    let log: Log
    var contacts: [Contact]
    var inbox: [PcInboxItem] = []
    var sendAnswers: [PcSent] = []
    var failAck = false
    var endAnswer = ContactChanged(status: .ok, epoch: 1, live: false)
    var undoAnswer = ContactChanged(status: .ok, epoch: 2, live: true)
    var sent: [PcSend] = []
    /// Runs as an ack arrives, to look at what is on disk at that moment.
    var onAck: (@Sendable () -> Void)?

    init(log: Log, contacts: [Contact]) { (self.log, self.contacts) = (log, contacts) }

    func listContacts() async throws -> [Contact] { contacts }
    var muteFails = false
    func setContactMute(_ contactId: String, muted: Bool) async throws -> Contact {
        if muteFails { throw URLError(.notConnectedToInternet) }
        var contact = contacts.first { $0.contactId == contactId }!
        contact.muted = muted
        return contact
    }
    func sendPersonChat(_ contactId: String, _ message: PcSend) async throws -> PcSent {
        log.add("send \(message.msgId)")
        sent.append(message)
        return sendAnswers.isEmpty ? PcSent(status: .ok, msgId: message.msgId) : sendAnswers.removeFirst()
    }
    func pcInbox(after: String?) async throws -> PcInbox {
        let page = inbox
        inbox = []
        return PcInbox(messages: page)
    }
    func pcAck(_ msgIds: [String]) async throws {
        log.add("ack \(msgIds.joined(separator: ","))")
        onAck?()
        if failAck { throw Down() }
    }
    func endContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged {
        log.add("end \(epoch)")
        return endAnswer
    }
    func undoEndContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged {
        log.add("undo \(epoch)")
        return undoAnswer
    }
}

/// Opens every row as its `ct` text, except one that says "bad".
private struct FakeSealer: PersonChatSealer {
    var userId = "user_kai"
    var hasBoxKey = true
    func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory) throws -> PcSend {
        PcSend(msgId: msgId, epoch: epoch, ct: text, sig: "s", recipients: directory.devices.map { PcRecipient(key: $0.key, epk: "e", wrap: "w") })
    }
    func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory,
              share: HostContract.ShareSystemEvent) throws -> PcSend {
        PcSend(msgId: msgId, epoch: epoch, ct: "share:\(share.event.rawValue):\(share.via ?? ""):\(share.ofUser):\(text)", sig: "s", recipients: [])
    }
    func open(_ item: PcInboxItem, directory: ContactDirectory?) throws -> PersonChatBody {
        if item.ct == "bad" { throw PersonChatCrypto.Failure.badWrap }
        // "added:<via>:<ofUser>" is a contactAdded line.
        if item.ct.hasPrefix("added:") {
            let parts = item.ct.split(separator: ":").map(String.init)
            return PersonChatBody(text: "A guest added you", ts: item.createdAt,
                                  share: HostContract.ShareSystemEvent(event: .contactAdded, ofUser: parts[2], via: parts[1]))
        }
        return PersonChatBody(text: item.ct, ts: item.createdAt)
    }
}

private final class FakeDisk: PersonChatDisk, @unchecked Sendable {
    let log: Log
    var failing = false
    var saved = PersonChatSnapshot()
    init(log: Log) { self.log = log }
    func load() -> PersonChatSnapshot { saved }
    func save(_ snapshot: PersonChatSnapshot) throws {
        if failing { throw Down() }
        log.add("write")
        saved = snapshot
    }
}

private let directory = ContactDirectory(devices: [
    DirectoryDevice(userId: "user_kai", key: "dev_me", boxKey: "b", boxSig: "s", platform: "ios", name: "iPhone", addedAt: 1)
], computers: [])

private func contact(live: Bool = true, epoch: Int64 = 1, role: ContactRole = .inviter, endedBy: ContactEndedBy? = nil,
                     directory: ContactDirectory? = directory) -> Contact {
    Contact(contactId: "ct_1", other: ContactPerson(userId: "user_jas", name: "Jasmine"), role: role, epoch: epoch, base: 1, live: live,
            endedBy: endedBy, endedAt: live ? nil : 5_000, directory: directory)
}

private func row(_ id: String, _ text: String, from: String = "user_jas", at: Int64 = 1_000) -> PcInboxItem {
    PcInboxItem(msgId: id, contactId: "ct_1", epoch: 1, senderUserId: from, senderKey: "k", ct: text, sig: "", epk: "", wrap: "", recipientsHash: "", createdAt: at)
}

@MainActor
private func make(contacts: [Contact] = [contact()], sealer: FakeSealer = FakeSealer()) -> (PersonChatStore, FakeCloud, FakeDisk, Log) {
    let log = Log()
    let cloud = FakeCloud(log: log, contacts: contacts)
    let disk = FakeDisk(log: log)
    let counter = Counter()
    let store = PersonChatStore(cloud: cloud, sealer: sealer, disk: disk, now: { Date(timeIntervalSince1970: 100) },
                                newMsgId: { "pm_\(counter.next())" }, pause: { _ in })
    return (store, cloud, disk, log)
}

@Test @MainActor func aMessageIsOnDiskBeforeItIsAcked() async {
    let (store, cloud, disk, log) = make()
    cloud.inbox = [row("pm_a", "hello"), row("pm_b", "there")]
    // What the disk holds at the moment the cloud hears the ack.
    let onDiskAtAck = Log()
    cloud.onAck = { onDiskAtAck.add(disk.saved.contacts["ct_1"]?.items.map(\.text).sorted().joined(separator: ",") ?? "") }
    await store.refresh()
    #expect(onDiskAtAck.all == ["hello,there"])
    let lines = log.all
    let write = lines.firstIndex(of: "write")
    let ack = lines.firstIndex { $0.hasPrefix("ack") }
    #expect(write != nil && ack != nil && write! < ack!)
    #expect(disk.saved.contacts["ct_1"]?.items.map(\.text).contains("hello") == true)
    #expect(lines.contains("ack pm_a,pm_b"))
}

@Test @MainActor func nothingIsAckedWhenTheWriteFails() async {
    let (store, cloud, disk, log) = make()
    await store.loadContacts()
    disk.failing = true
    cloud.inbox = [row("pm_a", "hello")]
    await store.collect()
    #expect(!log.all.contains { $0.hasPrefix("ack") })
}

@Test @MainActor func aMessageThatWontOpenIsKeptUnreadableAndAcked() async {
    let (store, cloud, _, log) = make()
    cloud.inbox = [row("pm_a", "bad"), row("pm_b", "fine")]
    await store.refresh()
    #expect(store.items("ct_1").map(\.kind).contains(.unreadable))
    #expect(log.all.contains("ack pm_a,pm_b"))
}

@Test @MainActor func aFailedAckLeavesTheMessagesKeptAndTheNextCollectDoesNotDoubleThem() async {
    let (store, cloud, _, _) = make()
    cloud.failAck = true
    cloud.inbox = [row("pm_a", "hello")]
    await store.refresh()
    cloud.inbox = [row("pm_a", "hello")]
    await store.collect()
    #expect(store.items("ct_1").filter { $0.kind == .theirs }.count == 1)
}

@Test @MainActor func sendingTwiceWithOneMessageIdIsOneMessage() async {
    let (store, cloud, _, _) = make()
    await store.loadContacts()
    cloud.sendAnswers = [PcSent(status: .duplicate)]
    let id = await store.send("  hi  ", to: "ct_1")
    #expect(id == "pm_1")
    #expect(store.items("ct_1").first?.text == "hi")
    #expect(store.items("ct_1").first?.delivery == .sent)
}

@Test @MainActor func recipientsChangedReSealsToTheFreshDirectoryAndSendsAgain() async {
    let (store, cloud, _, log) = make()
    await store.loadContacts()
    var fresh = directory
    fresh.devices.append(DirectoryDevice(userId: "user_jas", key: "dev_new", boxKey: "b", boxSig: "s", platform: "ios", name: "x", addedAt: 9))
    cloud.sendAnswers = [PcSent(status: .recipientsChanged, directory: fresh)]
    await store.send("hi", to: "ct_1")
    #expect(log.all.filter { $0 == "send pm_1" }.count == 2)
    #expect(cloud.sent.last?.recipients.count == 2)
    #expect(store.items("ct_1").first?.delivery == .sent)
}

@Test @MainActor func aSendToAnEndedContactIsNotSentBecauseRemoved() async {
    let (store, cloud, _, _) = make()
    await store.loadContacts()
    cloud.sendAnswers = [PcSent(status: .contactEnded)]
    cloud.contacts = [contact(live: false, endedBy: .me)]
    await store.send("hi", to: "ct_1")
    #expect(store.items("ct_1").first(where: { $0.kind == .mine })?.delivery == .failedRemoved)
}

@Test @MainActor func anEmptyOrTooLongMessageIsNotSent() async {
    let (store, _, _, log) = make()
    await store.loadContacts()
    #expect(await store.send("   ", to: "ct_1") == nil)
    #expect(await store.send(String(repeating: "a", count: PersonChatStore.characterLimit + 1), to: "ct_1") == nil)
    #expect(!log.all.contains { $0.hasPrefix("send") })
}

@Test @MainActor func aMessageLeftSendingWhenTheAppClosedComesBackAsNotSent() async {
    let log = Log()
    let disk = FakeDisk(log: log)
    var snapshot = PersonChatSnapshot()
    var state = PersonChatState()
    state.items = [PersonChatItem(id: "pm_x", contactId: "ct_1", kind: .mine, text: "hi", at: 1, delivery: .waiting)]
    snapshot.contacts["ct_1"] = state
    disk.saved = snapshot
    let store = PersonChatStore(cloud: FakeCloud(log: log, contacts: []), sealer: FakeSealer(), disk: disk)
    #expect(store.items("ct_1").first?.delivery == .failed)
}

@Test @MainActor func removeEndsAtTheEpochSeenAndNotesIt() async {
    let (store, cloud, _, log) = make()
    await store.loadContacts()
    cloud.endAnswer = ContactChanged(status: .ok, epoch: 1, live: false)
    cloud.contacts = [contact(live: false, endedBy: .me)]
    #expect(await store.remove("ct_1"))
    #expect(log.all.contains("end 1"))
    // The reload noted the same end: one line, not two.
    #expect(store.items("ct_1").filter { $0.kind == .removedByMe }.count == 1)
}

@Test @MainActor func theNotificationsSwitchShowsWhatTheCloudSaidAndRevertsOnAFailure() async {
    let (store, cloud, _, _) = make()
    await store.loadContacts()
    #expect(store.contact("ct_1")?.muted != true)
    await store.setMuted("ct_1", true)
    #expect(store.contact("ct_1")?.muted == true)
    #expect(store.error == nil)
    cloud.muteFails = true
    await store.setMuted("ct_1", false)
    #expect(store.contact("ct_1")?.muted == true)
    #expect(store.error == "Couldn't change notifications. Try again")
}

@Test @MainActor func aStaleRemoveSaysSomethingChanged() async {
    let (store, cloud, _, _) = make()
    await store.loadContacts()
    cloud.endAnswer = ContactChanged(status: .staleEpoch, epoch: 2, live: true)
    #expect(!(await store.remove("ct_1")))
    #expect(store.error == "Something changed. Try again.")
}

@Test @MainActor func undoReopensAtTheNewEpochKeepingHistory() async {
    let (store, cloud, _, log) = make(contacts: [contact(live: false, endedBy: .me)])
    await store.loadContacts()
    cloud.contacts = [contact(live: true, epoch: 2)]
    #expect(await store.undo("ct_1"))
    #expect(log.all.contains("undo 1"))
    #expect(store.items("ct_1").map(\.kind) == [.removedByMe, .addedBackByMe])
}

@Test @MainActor func aRemovedPersonsChatIsReadOnlyThenDeletedThenComesBackWhenAddedBack() async {
    let (store, cloud, _, _) = make(contacts: [contact(live: false, role: .invitee, endedBy: .them)])
    await store.loadContacts()
    #expect(store.rows.count == 1)
    store.deleteChat("ct_1")
    #expect(store.rows.isEmpty)
    cloud.contacts = [contact(live: true, epoch: 2, role: .invitee)]
    await store.loadContacts()
    #expect(store.rows.count == 1)
    #expect(store.items("ct_1").map(\.kind) == [.addedBackByThem])
}

@Test @MainActor func aNewDeviceOnTheOtherSideIsNotedAfterTheFirstLook() async {
    let (store, cloud, _, _) = make()
    await store.loadContacts()
    var more = directory
    more.devices.append(DirectoryDevice(userId: "user_jas", key: "dev_j1", boxKey: "b", boxSig: "s", platform: "ios", name: "Jasmine's phone", addedAt: 50))
    cloud.contacts = [contact(directory: more)]
    await store.loadContacts()
    let notice = store.items("ct_1").first { $0.kind == .newDevice }
    #expect(notice?.text == "iPhone")
}

@Test @MainActor func chatsStayHiddenUntilContactsAnswerAndTheDeviceHasABoxKey() async {
    let (store, _, _, _) = make()
    #expect(!store.ready && store.rows.isEmpty)
    await store.loadContacts()
    #expect(store.ready && store.rows.count == 1)
    var keyless = FakeSealer()
    keyless.hasBoxKey = false
    let (other, _, _, _) = make(sealer: keyless)
    await other.loadContacts()
    #expect(!other.ready && other.rows.isEmpty)
}

// MARK: the footer

@Test func aRemovedContactHasNoComposer() {
    #expect(PersonChatFooter.of(contact()) == .composer)
    #expect(PersonChatFooter.of(contact(live: false, endedBy: .me)) == .undoBar)
    #expect(PersonChatFooter.of(contact(live: false, role: .invitee, endedBy: .them)) == .readOnlyBar)
    // The one who ended it undoes it, whichever side added whom.
    #expect(PersonChatFooter.of(contact(live: false, role: .invitee, endedBy: .me)) == .undoBar)
    #expect(PersonChatFooter.of(contact(live: false, endedBy: .system)) == .readOnlyBar)
    #expect(PersonChatFooter.of(contact(), canRead: false) == .unavailable)
}

@Test func sentShowsUnderTheNewestMessageOnly() {
    let a = PersonChatItem(id: "a", contactId: "c", kind: .mine, text: "1", at: 1, delivery: .sent)
    let b = PersonChatItem(id: "b", contactId: "c", kind: .mine, text: "2", at: 2, delivery: .sent)
    let reply = PersonChatItem(id: "r", contactId: "c", kind: .theirs, text: "3", at: 3)
    #expect(PersonChatCaption.of(a, in: [a, b]) == nil)
    #expect(PersonChatCaption.of(b, in: [a, b]) == .sent)
    #expect(PersonChatCaption.of(b, in: [a, b, reply]) == nil)
}

@Test func aListedPersonMatchesOnlyOneContactOfThatName() {
    let jas = HostPerson(personId: "p1", name: "jasmine")
    #expect(PersonChatMatch.contact(for: jas, in: [contact()])?.contactId == "ct_1")
    // Mutual: a contact the other side added is a contact all the same.
    #expect(PersonChatMatch.contact(for: jas, in: [contact(role: .invitee)])?.contactId == "ct_1")
    let byAccount = HostPerson(personId: "p2", name: "x", userId: "user_jas")
    #expect(PersonChatMatch.contact(for: byAccount, in: [contact(role: .invitee)])?.contactId == "ct_1")
    #expect(PersonChatMatch.contact(for: jas, in: [contact(), contact()]) == nil)
}

@Test @MainActor func aContactAddedLineOfTheSenderShowsHowItWasAdded() async {
    let (store, cloud, _, _) = make()
    cloud.inbox = [row("pm_a", "added:scan:user_jas"), row("pm_b", "added:link:user_jas", at: 2_000)]
    await store.refresh()
    let items = store.items("ct_1")
    #expect(items.map(\.kind) == [.contactAdded, .contactAdded])
    #expect(items.map(\.text) == ["scan", "link"])
}

@Test @MainActor func aContactAddedLineOfAnotherAccountIsPlainText() async {
    let (store, cloud, _, _) = make()
    // Jasmine's message claiming Kai added her.
    cloud.inbox = [row("pm_a", "added:scan:user_kai")]
    await store.refresh()
    #expect(store.items("ct_1").map(\.kind) == [.theirs])
}

@Test @MainActor func theAdderSeesNoAddedYouLineOnTheirOtherPhone() async {
    let (store, cloud, _, _) = make()
    cloud.inbox = [row("pm_a", "added:scan:user_kai", from: "user_kai")]
    await store.refresh()
    #expect(store.items("ct_1").isEmpty)
}

@Test @MainActor func aBelievedContactAddedLineRaisesTheBannerOnce() async {
    let (store, cloud, _, _) = make()
    await store.loadContacts()
    cloud.inbox = [row("pm_a", "added:scan:user_jas")]
    await store.collect()
    #expect(store.addedBanner?.contactId == "ct_1")
    store.addedBanner = nil
    // The same row again is not news.
    store.take(row("pm_a", "added:scan:user_jas"))
    #expect(store.addedBanner == nil)
}

@Test @MainActor func anUnbelievedOrOwnOrOldContactAddedLineRaisesNoBanner() async {
    let (store, _, _, _) = make()
    store.take(row("pm_a", "added:scan:user_kai"))
    store.take(row("pm_b", "added:scan:user_kai", from: "user_kai"))
    store.take(row("pm_c", "added:scan:user_jas", at: -11 * 60_000))
    #expect(store.addedBanner == nil)
}

@Test @MainActor func announcingAnAddSealsOneContactAddedMessage() async {
    let (store, cloud, _, _) = make()
    await store.announceAdded(contact(), via: .link, myName: "Kai")
    #expect(cloud.sent.count == 1)
    #expect(cloud.sent.first?.ct == "share:contactAdded:link:user_kai:Kai added you")
}

@Test @MainActor func anAnnounceThatMeetsANewDirectoryReSealsOnce() async {
    let (store, cloud, _, _) = make()
    cloud.sendAnswers = [PcSent(status: .recipientsChanged, directory: directory), PcSent(status: .ok)]
    await store.announceAdded(contact(), via: .scan, myName: nil)
    #expect(cloud.sent.count == 2)
    #expect(cloud.sent.first?.ct.hasSuffix("You were added as a contact") == true)
}

// MARK: sharing is by ownership, not role

private let designer = PersonChatAgentChoice(agent: "designer", name: "Designer")

@Test @MainActor func anInviteeWhoOwnsAgentsCanShareAndMention() async {
    let (store, _, _, _) = make(contacts: [contact(role: .invitee)])
    await store.refresh()
    store.shareable = [designer]
    #expect(store.ownsAgents)
    #expect(store.takesAgents("ct_1"))
}

@Test @MainActor func anAccountWithNoAgentsHasNoShareEntryWhateverItsRole() async {
    for role in [ContactRole.inviter, .invitee] {
        let (store, _, _, _) = make(contacts: [contact(role: role)])
        await store.refresh()
        #expect(!store.ownsAgents)
        #expect(!store.takesAgents("ct_1"))
    }
}

@Test @MainActor func anEndedOrPausedChatTakesNoAgents() async {
    let (store, _, _, _) = make(contacts: [contact(live: false, role: .invitee, endedBy: .them)])
    await store.refresh()
    store.mentionable = [designer]
    #expect(!store.takesAgents("ct_1"))
}
