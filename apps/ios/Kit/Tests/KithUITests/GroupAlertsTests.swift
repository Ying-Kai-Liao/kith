import Foundation
import Testing
@testable import KithKit
@testable import KithUI

@MainActor struct GroupAlertsTests {
    @Test func aMutedRowSaysSoAndDropsTheBold() {
        let muted = CrewRowModel(id: "1", shape: .person(personId: "p"), name: "Market stall", count: 5, messages: 5, muted: true)
        #expect(!muted.boldName)
        #expect(muted.accessibilityText == "Market stall, notifications off, 5 new messages")
        let loud = CrewRowModel(id: "1", shape: .person(personId: "p"), name: "Spring menu", count: 1, messages: 1)
        #expect(loud.boldName)
        #expect(loud.accessibilityText == "Spring menu, 1 new message")
        let question = CrewRowModel(id: "1", shape: .person(personId: "p"), name: "coder", count: 1)
        #expect(!question.boldName)
        #expect(question.accessibilityText == "coder, 1 waiting")
    }

    @Test func aRowReadsQuestionsApartFromMessages() {
        let both = CrewRowModel(id: "1", shape: .person(personId: "p"), name: "Spring menu", count: 5, messages: 3)
        #expect(both.accessibilityText == "Spring menu, 3 new messages, 2 questions waiting")
        let one = CrewRowModel(id: "1", shape: .person(personId: "p"), name: "Spring menu", count: 2, messages: 1)
        #expect(one.accessibilityText == "Spring menu, 1 new message, 1 question waiting")
    }

    /// An invited person's store in one room, connected to a fake computer.
    private func invited(_ fake: FakeRemote, _ body: (BotStore) async throws -> Void) async throws {
        let suite = "GroupAlertsTests.\(UUID().uuidString)"
        let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        await fake.setHello(#"{"hostId":"h1","name":"Mac","version":"0.1.0","protocol":1,"minProtocol":1,"os":"macos","backends":[],"rev":0,"grantedAgents":[]}"#)
        await fake.answer("myRooms", #"{"rooms":[{"id":"r","name":"Spring menu","agents":[],"stay":1,"unread":1,"unreadPeople":1,"muted":false}]}"#)
        let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: "test"), storage: storage) { fake }
        store.roomsRefreshDelay = .milliseconds(10)
        store.setActive(true)
        defer { store.setActive(false); store.retire() }
        #expect(await until { await fake.subscribed })
        await fake.emit(#"{"type":"hello","hostId":"h1","rev":0}"#)
        #expect(await until { store.myRooms["r"] != nil })
        try await body(store)
    }

    private let fromInes = #"{"type":"entry","entry":{"id":"m1","seq":1,"botId":"r","rev":2,"kind":"user","turn":1,"data":{"text":"hi","sender":{"person":"p_1","name":"Ines Duarte"}},"createdAt":1,"updatedAt":1}}"#

    @Test func anEntryReadsTheRoomListAgain() async throws {
        let fake = FakeRemote(.ready(.direct))
        try await invited(fake) { store in
            #expect(store.bots["r"]?.unreadPeople == 1)
            let before = await fake.calls.filter { $0 == "myRooms" }.count
            await fake.emit(fromInes)
            #expect(await until { await fake.calls.filter { $0 == "myRooms" }.count == before + 1 })
            #expect(await until { store.bots["r"]?.lastMessage == "Ines: hi" })
        }
    }

    @Test func aMessageInAnInvitedPersonsOpenChatIsRead() async throws {
        let fake = FakeRemote(.ready(.direct))
        try await invited(fake) { store in
            store.setReading(UUID(), botId: "r", thread: nil, active: true)
            #expect(await until { await fake.readReceipts.count == 1 })
            #expect(store.isReading("r"))
            await fake.emit(fromInes)
            #expect(await until { await fake.readReceipts.count == 2 })
            // A list made before the receipt arrived doesn't bring the number back.
            #expect(await until { store.bots["r"]?.lastMessage == "Ines: hi" })
            #expect(store.bots["r"]?.unreadPeople == 0 && store.bots["r"]?.unread == 0)
        }
    }

    @Test func muteIsShownAtOnceAndPutBackWhenItFails() async throws {
        let fake = FakeRemote(.ready(.direct))
        try await invited(fake) { store in
            #expect(await store.setRoomMuted("r", true))
            #expect(store.myRooms["r"]?.muted == true)
            await fake.fail("muteRoom", times: 1)
            #expect(await store.setRoomMuted("r", false) == false)
            #expect(store.myRooms["r"]?.muted == true)
        }
    }

    @Test func aTappedBannerForARoomTheyLeftGoesBackToTheList() async throws {
        let fake = FakeRemote(.ready(.direct))
        try await invited(fake) { store in
            var gone = 0
            store.openedFromNotice("r") { gone += 1 }
            try await Task.sleep(for: .milliseconds(100))
            #expect(gone == 0)
            await fake.answer("myRooms", #"{"rooms":[]}"#)
            store.openedFromNotice("r") { gone += 1 }
            #expect(await until { gone == 1 })
        }
    }

    @Test func aHostThatCannotMuteIsNeverAskedTo() async throws {
        let fake = FakeRemote(.ready(.direct))
        try await invited(fake) { store in
            store.myRooms["r"]?.muted = nil
            #expect(await store.setRoomMuted("r", true) == false)
            #expect(store.myRooms["r"]?.muted == nil)
            #expect(await !fake.calls.contains("muteRoom"))
        }
    }
}
