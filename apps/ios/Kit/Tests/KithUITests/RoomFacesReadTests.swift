import Foundation
import Testing
@testable import KithKit
@testable import KithUI

/// What the phone asks the computer for on a connect, so its groups' pictures have faces.
private actor PeopleHostStub: HostTransport {
    private(set) var calls: [String] = []
    private var broken: Set<String> = []

    func breakRoom(_ room: String) { broken.insert(room) }

    nonisolated func call(_ method: String, body: Data, timeout: TimeInterval) async throws -> Data { try await answer(method, body) }

    private func answer(_ method: String, _ body: Data) throws -> Data {
        calls.append(method)
        switch method {
        case "people": return Data(#"{"people":[{"personId":"sam","name":"Sam"}]}"#.utf8)
        case "roomPeople":
            let sent = (try? JSONSerialization.jsonObject(with: body) as? [String: Any]) ?? [:]
            if broken.contains(sent["room"] as? String ?? "") { throw HostError.http(500, "boom") }
            return Data(#"{"enabled":true,"gen":1,"people":[{"person":"sam","joinedGen":1}]}"#.utf8)
        default: throw HostError.http(404, "Not found")
        }
    }

    nonisolated func stream(_ request: HostStreamRequest) -> AsyncThrowingStream<Data, Error> { AsyncThrowingStream { $0.finish() } }
    nonisolated func states() -> AsyncStream<LinkState> { AsyncStream { $0.finish() } }
}

@MainActor
struct RoomFacesReadTests {
    private func store(_ host: PeopleHostStub, groups: [String]) throws -> BotStore {
        let (storage, _) = context()
        let store = BotStore(computer: randomComputer("Mac"), storage: storage)
        store.client = HostClient(transport: host)
        for id in groups {
            let json = #"{"id":"\#(id)","name":"Group","kind":"group","rev":1,"lastAt":1}"#
            store.bots[id] = try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
        }
        return store
    }

    @Test func severalGroupsReadThePeopleListOnce() async throws {
        let host = PeopleHostStub()
        let store = try store(host, groups: ["g1", "g2", "g3"])
        await store.rereadFaces()
        let calls = await host.calls
        #expect(calls.filter { $0 == "people" }.count == 1)
        #expect(calls.filter { $0 == "roomPeople" }.count == 3)
        #expect(store.roomStays.count == 3)
    }

    @Test func aFailedReadKeepsTheGroupAsItWas() async throws {
        let host = PeopleHostStub()
        let store = try store(host, groups: ["g1", "g2"])
        await store.rereadFaces()
        await host.breakRoom("g1")
        await store.rereadFaces()
        #expect(store.roomPeopleEnabled["g1"] == true)
        #expect(store.roomStays["g1"]?.map(\.person) == ["sam"])
    }
}
