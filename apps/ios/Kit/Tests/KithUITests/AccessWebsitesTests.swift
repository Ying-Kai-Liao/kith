import Foundation
import Testing
@testable import KithKit
@testable import KithUI

/// A host with one website and, once asked, one more; `failing` names the methods that answer with an error.
private actor WebsiteHost: HostTransport {
    private(set) var calls: [String] = []
    private var failing: [String: HostError] = [:]
    private var budgets = #"{}"#
    private var hosts = ["example.com"]

    func fail(_ method: String, _ error: HostError?) { failing[method] = error }
    func share(with budgets: String) { self.budgets = budgets }

    nonisolated func call(_ method: String, body: Data, timeout: TimeInterval) async throws -> Data { try await answer(method, body) }

    private func row(_ host: String) -> String {
        #"{"key":"domain:coder:*:\#(host)","kind":"domain","agent":"coder","person":"*","target":"\#(host)","approved_by":"owner"}"#
    }

    private func answer(_ method: String, _ body: Data) throws -> Data {
        calls.append(method)
        if let error = failing[method] { throw error }
        let sent = (try? JSONSerialization.jsonObject(with: body) as? [String: Any]) ?? [:]
        let text: String
        switch method {
        case "accessLedger": text = #"{"grants":[\#(hosts.map(row).joined(separator: ","))]}"#
        case "agentPeople": text = #"{"agent":"coder","month":"2026-12","people":{},"budgets":\#(budgets)}"#
        case "people": text = #"{"people":[{"personId":"sam","name":"Sam"}]}"#
        case "addGuestSite":
            let host = sent["host"] as? String ?? ""
            hosts.append(host)
            text = #"{"added":\#(row(host))}"#
        case "removeGrant":
            hosts.removeAll { (sent["key"] as? String)?.hasSuffix($0) == true }
            text = "{}"
        default: throw HostError.http(404, "Not found")
        }
        return Data(text.utf8)
    }

    nonisolated func stream(_ request: HostStreamRequest) -> AsyncThrowingStream<Data, Error> { AsyncThrowingStream { $0.finish() } }
    nonisolated func states() -> AsyncStream<LinkState> { AsyncStream { $0.finish() } }
}

@MainActor
struct AccessWebsitesTests {
    private func loaded(_ host: WebsiteHost) async -> AccessStore {
        let store = AccessStore(agent: "coder") { HostClient(transport: host) }
        await store.load()
        return store
    }

    private func sites(_ store: AccessStore) -> [String] {
        guard case .loaded(let grants) = store.ledger else { return [] }
        return AccessTab.websites(grants).map(\.target)
    }

    @Test func anAddedSiteShows() async {
        let host = WebsiteHost()
        let store = await loaded(host)
        #expect(await store.addSite("example.org") == nil)
        #expect(sites(store) == ["example.com", "example.org"])
        #expect(store.canAddSite)
    }

    @Test func twoAddsAtOnceSendOneCall() async {
        let host = WebsiteHost()
        let store = await loaded(host)
        async let first = store.addSite("example.org")
        async let second = store.addSite("example.org")
        _ = await (first, second)
        #expect(await host.calls.filter { $0 == "addGuestSite" }.count == 1)
    }

    @Test func aHostThatCannotAddHidesTheRowAndKeepsTheList() async {
        let host = WebsiteHost()
        await host.fail("addGuestSite", .http(400, "Unknown method"))
        let store = await loaded(host)
        #expect(await store.addSite("example.org") == nil)
        #expect(!store.canAddSite)
        #expect(sites(store) == ["example.com"])
    }

    @Test func aFailedAddAndAFailedRemoveSayItInOurWordsAndKeepTheList() async throws {
        let host = WebsiteHost()
        let store = await loaded(host)
        await host.fail("addGuestSite", .http(500, "boom"))
        #expect(await store.addSite("example.org") == "Couldn't add example.org. Try again.")
        await host.fail("removeGrant", .http(500, "boom"))
        guard case .loaded(let grants) = store.ledger else { Issue.record("no ledger"); return }
        await store.remove(try #require(grants.first))
        #expect(store.siteError == "Couldn't remove example.com. Try again.")
        #expect(store.removeError == nil)
        #expect(sites(store) == ["example.com"])
    }

    @Test func someoneWithNoGrantIsNamedRatherThanOnlyYou() async {
        let host = WebsiteHost()
        await host.share(with: #"{"sam":null}"#)
        let store = await loaded(host)
        #expect(store.persons?.map(\.name) == ["Sam"])
    }
}
