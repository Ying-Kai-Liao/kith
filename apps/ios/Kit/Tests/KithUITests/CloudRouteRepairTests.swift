import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func savedComputer(_ name: String, keyByte: UInt8) -> Computer {
    let key = Data(repeating: keyByte, count: 32)
    let encoded = key.base64EncodedString()
        .replacingOccurrences(of: "+", with: "-")
        .replacingOccurrences(of: "/", with: "_")
        .replacingOccurrences(of: "=", with: "")
    return Computer(id: RelayCrypto.computerId(signKey: key), name: name, signKey: encoded)
}

private final class AccountListStub: URLProtocol, @unchecked Sendable {
    nonisolated(unsafe) static var body = Data()
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let response = HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Self.body)
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}

/// A phone whose computer it was invited to lost its relay address to a guest hello without `cloud` recovers when
/// the account lists it. The owner's own computer without cloud (the owner switched it off) is left as it is.
@MainActor @Test(.serialized) func anInvitedComputerThatLostItsRelayGetsTheAccountsBack() async throws {
    let suite = "CloudRouteRepair.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let storage = SharedStore.Context(accountID: "guest-account", suite: suite)
    let lost = savedComputer("Kai's Mac", keyByte: 1)
    let paired = savedComputer("By QR", keyByte: 2)
    let own = savedComputer("My Mac", keyByte: 3)
    storage.computers = [lost, paired, own]
    let base = URL(string: "https://cloud.example.dev")!
    let listed = #"{"computers":[{"computerId":"\#(lost.id)","name":"Kai's Mac","signKey":"\#(lost.signKey)","role":"member"},{"computerId":"\#(own.id)","name":"My Mac","signKey":"\#(own.signKey)","role":"owner"}]}"#
    AccountListStub.body = Data(listed.utf8)
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [AccountListStub.self]
    let cloud = CloudClient(baseURL: base, identity: nil, session: URLSession(configuration: config)) { "jwt" }
    var opened: [Computer] = []
    let accounts = AccountStore(storage: storage, cloud: cloud, inviteTokens: nil) { computer in
        opened.append(computer)
        return BotStore(computer: computer, storage: storage) { FakeRemote(.connecting) }
    }
    defer { accounts.retire() }
    accounts.setActive(false)
    #expect(opened.count == 3 && opened.allSatisfy { $0.cloud == nil })

    await accounts.refreshCloud()

    // The invited computer has the account's cloud again, saved and in the store that now runs it.
    #expect(accounts.computers.first { $0.id == lost.id }?.cloud == base)
    #expect(storage.computers.first { $0.id == lost.id }?.cloud == base)
    #expect(accounts.store(for: lost.id)?.computer.cloud == base)
    #expect(opened.last?.id == lost.id && opened.last?.cloud == base, "the transport is started again with the relay")
    // One the account doesn't list is not given a cloud it never had.
    #expect(accounts.computers.first { $0.id == paired.id }?.cloud == nil)
    #expect(storage.computers.first { $0.id == paired.id }?.cloud == nil)
    // The owner's own computer keeps the cloud off and its store is not reopened.
    #expect(accounts.computers.first { $0.id == own.id }?.cloud == nil)
    #expect(storage.computers.first { $0.id == own.id }?.cloud == nil)
    #expect(opened.filter { $0.id == own.id }.count == 1, "the owner's store is opened once, at launch")

    // A second refresh repairs nothing more and reopens nothing.
    let before = opened.count
    await accounts.refreshCloud()
    #expect(opened.count == before)
}
