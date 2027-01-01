import Foundation
import Testing
@testable import KithKit

private func room(youPhoto: String?, otherPhoto: String? = "b") -> HostContract.MyRoom {
    HostContract.MyRoom(id: "g", name: "Spring menu", agents: [], ownerName: "Rowan", stay: 1, members: [
        HostContract.MyRoomMember(name: "Rowan", owner: true, you: false, photo: otherPhoto),
        HostContract.MyRoomMember(name: "Ines", owner: false, you: true, key: "p_1", photo: youPhoto),
    ])
}

private let open = HostContract.RoomPerson(person: "ines", joinedGen: 1)
private let left = HostContract.RoomPerson(person: "ines", joinedGen: 1, leftGen: 2)

@Suite struct PhotoNoticeTests {
    @Test func invitedPersonNeedsOwnPhotoInTheGroup() {
        #expect(PhotoNotice.member(room(youPhoto: "a"), live: true) == .yes)
        // Someone else's photo, or a host before photos, is not yours.
        #expect(PhotoNotice.member(room(youPhoto: nil), live: true) == .no)
    }

    @Test func ownerNeedsAPhotoAndSomeoneInTheGroup() {
        #expect(PhotoNotice.owner(photo: "a", enabled: true, stays: [open], live: true) == .yes)
        #expect(PhotoNotice.owner(photo: nil, enabled: true, stays: [open], live: true) == .no)
        #expect(PhotoNotice.owner(photo: "a", enabled: false, stays: [open], live: true) == .no)
        #expect(PhotoNotice.owner(photo: "a", enabled: true, stays: [], live: true) == .no)
        #expect(PhotoNotice.owner(photo: "a", enabled: true, stays: [left], live: true) == .no)
    }

    @Test func cachedListsStartNothing() {
        #expect(PhotoNotice.member(room(youPhoto: "a"), live: false) == .unknown)
        #expect(PhotoNotice.owner(photo: "a", enabled: true, stays: [open], live: false) == .unknown)
        var session = PhotoNoticeSession()
        session.update(chat: "g", here: .unknown, told: false)
        #expect(session.chat == nil)
    }

    @Test func lineStartsOnlyWhenShownAndNotTold() {
        var session = PhotoNoticeSession()
        session.update(chat: "g", here: .yes, told: true)
        #expect(session.chat == nil)
        session.update(chat: "g", here: .no, told: false)
        #expect(session.chat == nil)
        session.update(chat: "g", here: .yes, told: false)
        #expect(session.chat == "g")
    }

    @Test func lineStaysThroughADropAndGoesWithThePhoto() {
        var session = PhotoNoticeSession()
        session.update(chat: "g", here: .yes, told: false)
        session.update(chat: "g", here: .unknown, told: false)
        #expect(session.chat == "g")
        session.count(.init(after: 10))
        // Counted: told is now true, and the line stays where it is.
        session.update(chat: "g", here: .yes, told: true)
        #expect(session.chat == "g" && session.mark?.after == 10)
        session.update(chat: "g", here: .no, told: true)
        #expect(session.chat == nil)
        session.update(chat: "g", here: .yes, told: true)
        #expect(session.chat == nil)
    }

    @Test func nameStepSavedWhileTheLineWaitsTakesItAway() {
        var session = PhotoNoticeSession()
        session.update(chat: "g", here: .yes, told: false)
        session.update(chat: "g", here: .yes, told: true)
        #expect(session.chat == nil)
    }

    @Test func anotherChatStartsOver() {
        var session = PhotoNoticeSession()
        session.update(chat: "g", here: .yes, told: false)
        session.count(.init(after: 10))
        session.update(chat: "h", here: .yes, told: true)
        #expect(session.chat == nil && session.mark == nil)
    }

    @Test func lineFollowsTheNewestUntilCountedThenStaysPut() {
        var session = PhotoNoticeSession()
        session.update(chat: "g", here: .yes, told: false)
        #expect(session.index(in: [(1, nil), (2, nil)]) == 2)
        #expect(session.index(in: [(1, nil), (2, nil), (3, nil)]) == 3)
        session.count(.init(after: 3, pending: ["local-a"]))
        // A second count moves nothing.
        session.count(.init(after: 9))
        #expect(session.index(in: [(1, nil), (3, nil), (4, nil)]) == 2)
        #expect(session.index(in: []) == 0)
        // Unsent before the count stays above; sent after it goes under, whatever this phone's clock says.
        #expect(session.index(in: [(3, nil), (2, "local-a")]) == 2)
        #expect(session.index(in: [(3, nil), (2, "local-b")]) == 1)
    }

    @Test func countsAfterOneUnbrokenSecond() {
        var dwell = PhotoNoticeDwell()
        let start = ContinuousClock.now
        let ticks = [(true, 0), (true, 900), (false, 950), (true, 1100), (true, 1900), (true, 2100)].map { visible, ms in
            dwell.tick(visible: visible, at: start + .milliseconds(ms))
        }
        #expect(ticks == [false, false, false, false, false, true])
    }

    @Test func photoToldIsPerAccountAndKeptThroughSignOutAndRestart() {
        let suite = "photo-told-\(UUID().uuidString)"
        defer { UserDefaults.standard.removePersistentDomain(forName: suite) }
        let account = UUID().uuidString
        #expect(!SharedStore.Context(accountID: account, suite: suite).photoTold)
        SharedStore.Context(accountID: account, suite: suite).photoTold = true
        // A new context is what a restart reads.
        #expect(SharedStore.Context(accountID: account, suite: suite).photoTold)
        SharedStore.Context(accountID: account, suite: suite).erase()
        #expect(SharedStore.Context(accountID: account, suite: suite).photoTold)
        #expect(!SharedStore.Context(accountID: account + "b", suite: suite).photoTold)
    }

    @Test func onlyANameStepThatSaidPhotoCounts() {
        #expect(NameStepWords.saysPhoto(room: "Spring menu", photos: true))
        #expect(!NameStepWords.saysPhoto(room: "Spring menu", photos: false))
        #expect(!NameStepWords.saysPhoto(room: nil, photos: true))
    }
}
