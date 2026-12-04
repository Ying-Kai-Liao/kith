import Foundation
import Testing
@testable import KithKit

@MainActor
struct MemberWorkTests {
    private func topic(_ id: String, line: String = "Subtitles", open: (String, String) = ("room", "demo"), at: Int64 = 1000,
                       waiting: String? = nil, agents: [String] = ["video"]) -> HostContract.MemberWorkTopic {
        HostContract.MemberWorkTopic(id: id, title: "Title \(id)", line: line, open: .init(kind: open.0, id: open.1), updatedAt: at,
                                     waitingOn: waiting, ownerName: waiting == "owner" ? "Kai" : nil, agents: agents)
    }

    @Test func yourCallLineReadsTheLineThenYourCall() {
        let t = topic("a", line: "Subtitles.", waiting: "you")
        #expect(MemberWorkBoard.line(t, source: "5 Dec demo", owner: "Kai") == "5 Dec demo \u{00B7} Subtitles: your call")
    }

    @Test func ownersCallEndsWithWaitingOnThem() {
        let t = topic("a", line: "Report fix is merged.", waiting: "owner")
        #expect(MemberWorkBoard.line(t, source: "5 Dec demo", owner: "Kai") == "5 Dec demo \u{00B7} Waiting on Kai")
    }

    @Test func plainTopicIsSourceAndLine() {
        let t = topic("a", line: "On demo.", open: ("chat", "c1"))
        #expect(MemberWorkBoard.line(t, source: "Your chat with Kai", owner: "Kai") == "Your chat with Kai \u{00B7} On demo")
    }

    @Test func sourceNamesTheOwnerForChatAndTheRoomForRooms() {
        #expect(MemberWorkBoard.sourceName(.init(kind: "chat", id: "c1"), owner: "Kai", roomNames: [:]) == "Your chat with Kai")
        #expect(MemberWorkBoard.sourceName(.init(kind: "room", id: "r1"), owner: "Kai", roomNames: ["r1": "5 Dec demo"]) == "5 Dec demo")
    }

    @Test func yourCallRowsComeFirstThenNewest() {
        let list = [topic("old", at: 100), topic("new", at: 300), topic("call", at: 50, waiting: "you"), topic("mid", at: 200, waiting: "owner")]
        #expect(MemberWorkBoard.order(list).map(\.id) == ["call", "new", "mid", "old"])
    }

    @Test func oneSectionPerComputerEvenWithOne() {
        let one = MemberWorkBoard.sections([MemberWorkInput(computerId: "mac", owner: "Kai", topics: [topic("a")], roomNames: ["demo": "5 Dec demo"], unreachable: false)])
        #expect(one.count == 1)
        #expect(one[0].owner == "Kai" && one[0].count == "1 topic")
        let two = MemberWorkBoard.sections([
            MemberWorkInput(computerId: "mac", owner: "Kai", topics: [topic("a"), topic("b")], roomNames: [:], unreachable: false),
            MemberWorkInput(computerId: "pc", owner: "Mia", topics: [], roomNames: [:], unreachable: true),
        ])
        #expect(two.map(\.owner) == ["Kai", "Mia"])
        #expect(two[0].count == "2 topics")
        #expect(two[1].unreachable)
    }

    @Test func topicsOfDifferentSourcesStaySeparateAndFaceIsTheLastAgent() {
        let rows = MemberWorkBoard.sections([MemberWorkInput(
            computerId: "mac", owner: "Kai",
            topics: [topic("t", open: ("room", "demo"), agents: ["coder", "video"]), topic("t", open: ("chat", "kai"), agents: ["coder"])],
            roomNames: ["demo": "5 Dec demo"], unreachable: false)])[0].rows
        #expect(rows.count == 2)
        #expect(Set(rows.map(\.id)).count == 2)
        #expect(rows.first { $0.source == "5 Dec demo" }?.agent == "video")
    }

    @Test func unreachableOnlyShowsWhenThereAreNoRows() {
        let s = MemberWorkBoard.sections([MemberWorkInput(computerId: "mac", owner: "Kai", topics: [topic("a")], roomNames: [:], unreachable: true)])
        #expect(!s[0].unreachable)
    }

    @Test func partsKeepTheTailApartFromTheCuttableMiddle() {
        let you = MemberWorkBoard.lineParts(topic("a", line: "Subtitles.", waiting: "you"), source: "5 Dec demo", owner: "Kai")
        #expect(you.middle == "Subtitles" && you.tail == ": your call")
        let owner = MemberWorkBoard.lineParts(topic("a", line: "Report fix is merged.", waiting: "owner"), source: "5 Dec demo", owner: "Kai")
        #expect(owner.middle.isEmpty && owner.tail == "Waiting on Kai")
    }

    @Test func footerNamesTheOwner() {
        #expect(MemberWorkBoard.footer(owners: ["Kai"]) == "Only topics you\u{2019}re part of. Everything else stays Kai\u{2019}s.")
        #expect(MemberWorkBoard.footer(owners: ["Mia"]).contains("Everything else stays Mia\u{2019}s"))
        #expect(MemberWorkBoard.footer(owners: ["Jonas"]).hasSuffix("stays Jonas\u{2019}s."))
        #expect(MemberWorkBoard.footer(owners: ["Kai", "Mia"]) == "Only topics you\u{2019}re part of. Everything else stays with its owner.")
    }

    // MARK: the store

    private final class FakeHost: MemberWorkHost, @unchecked Sendable {
        var answer: Result<[HostContract.MemberWorkTopic], Error> = .success([])
        var calls = 0
        func memberWork() async throws -> [HostContract.MemberWorkTopic] {
            calls += 1
            try await Task.sleep(for: .milliseconds(50))
            return try answer.get()
        }
    }

    @Test func aHostWithoutTheReadShowsTheEmptyStateNotAnError() async {
        let host = FakeHost()
        host.answer = .failure(NSError(domain: "kith", code: 1, userInfo: [NSLocalizedDescriptionKey: "unknown method"]))
        let store = MemberWorkStore(host: { host })
        await store.load()
        #expect(store.phase == .ready && store.topics.isEmpty)
    }

    @Test func anUnreachableHostSaysSoUntilThereIsSomethingToShow() async {
        let host = FakeHost()
        host.answer = .failure(NSError(domain: "kith", code: 2, userInfo: [NSLocalizedDescriptionKey: "offline"]))
        let store = MemberWorkStore(host: { host })
        await store.load()
        #expect(store.phase == .unreachable)
        host.answer = .success([topic("a")])
        await store.load()
        #expect(store.phase == .ready && store.topics.count == 1)
        host.answer = .failure(NSError(domain: "kith", code: 2, userInfo: [NSLocalizedDescriptionKey: "offline"]))
        await store.load()
        #expect(store.phase == .ready && store.topics.count == 1)
    }

    @Test func rapidLoadsShareOneReadInFlightAndAskForOneMore() async {
        let host = FakeHost()
        let store = MemberWorkStore(host: { host })
        async let a: Void = store.load()
        async let b: Void = store.load()
        async let c: Void = store.load()
        _ = await (a, b, c)
        #expect(host.calls == 2)
    }

    @Test func leavingEmptiesTheList() async {
        let host = FakeHost()
        host.answer = .success([topic("a")])
        let store = MemberWorkStore(host: { host })
        await store.load()
        host.answer = .success([])
        await store.load()
        #expect(store.topics.isEmpty && store.phase == .ready)
    }
}
