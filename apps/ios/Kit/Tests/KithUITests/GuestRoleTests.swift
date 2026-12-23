import Foundation
import Testing
@testable import KithKit
@testable import KithUI

/// A guest is a guest before the Mac answers: the role a phone already knows stands until hello, then hello decides.

private final class Tokens: InviteTokenStore, @unchecked Sendable {
    var invites: [ComputerID: StoredInvite] = [:]
    func stored(for computer: ComputerID) -> StoredInvite? { invites[computer] }
    func keep(_ invite: StoredInvite, for computer: ComputerID) throws { invites[computer] = invite }
    func forget(_ computer: ComputerID) { invites[computer] = nil }
}

private let invite = StoredInvite(inviteId: "inv_1", token: String(repeating: "a", count: 43))

private func mac(_ name: String, keyByte: UInt8) -> Computer {
    let key = Data(repeating: keyByte, count: 32)
    let encoded = key.base64EncodedString().replacingOccurrences(of: "+", with: "-")
        .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    return Computer(id: RelayCrypto.computerId(signKey: key), name: name, signKey: encoded)
}

private func hello(guest: Bool) throws -> Hello {
    let extra = guest ? #","grantedAgents":[{"agent":"house","role":"guest"}]"# : ""
    let json = #"{"hostId":"h1","name":"Mac","version":"0.1.0","protocol":1,"minProtocol":1,"os":"macos","rev":4\#(extra)}"#
    return try JSONDecoder().decode(Hello.self, from: Data(json.utf8))
}

private func context(_ account: String) -> (SharedStore.Context, String) {
    let suite = "GuestRoleTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: account, suite: suite)
    storage.erase()
    return (storage, suite)
}

@MainActor private func accounts(_ storage: SharedStore.Context, cloud: CloudClient? = nil, tokens: Tokens) -> AccountStore {
    let store = AccountStore(storage: storage, cloud: cloud, inviteTokens: tokens) { computer in
        BotStore(computer: computer, storage: storage) { FakeRemote(.connecting) }
    }
    store.setActive(false)
    return store
}

@MainActor @Test func aKeptInviteMakesAGuestBeforeHelloAndAnOwnedComputerStaysOwned() throws {
    let (storage, suite) = context("guest_one")
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let own = mac("Mine", keyByte: 11), theirs = mac("Theirs", keyByte: 12)
    storage.computers = [own, theirs]
    let tokens = Tokens()
    tokens.invites[theirs.id] = invite
    let all = accounts(storage, tokens: tokens)
    defer { all.retire() }

    // No hello: the Mac hasn't answered.
    #expect(all.store(for: theirs.id)?.isOwner == false)
    #expect(all.store(for: own.id)?.isOwner == true)
}

@MainActor @Test func joiningByInviteMarksTheOpenStore() throws {
    let (storage, suite) = context("guest_two")
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let theirs = mac("Theirs", keyByte: 13)
    storage.computers = [theirs]
    let all = accounts(storage, tokens: Tokens())
    defer { all.retire() }
    #expect(all.store(for: theirs.id)?.isOwner == true)

    try all.keepInvite(invite, for: theirs.id)
    #expect(all.store(for: theirs.id)?.isOwner == false)
}

@MainActor @Test func helloDecidesOverWhatWasStored() throws {
    let (storage, suite) = context("guest_three")
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: mac("Mac", keyByte: 14), storage: storage) { FakeRemote(.connecting) }
    defer { store.retire() }

    store.knownMember = true
    store.hello = try hello(guest: false)
    #expect(store.isOwner)
    // It corrected the stored role, so losing the Mac again keeps the owner's controls.
    store.hello = nil
    #expect(store.isOwner)

    store.hello = try hello(guest: true)
    #expect(!store.isOwner)
    store.hello = nil
    #expect(!store.isOwner)
}

@MainActor @Test func theCacheCarriesTheRoleToAPhoneWithoutTheInvite() async throws {
    let (storage, suite) = context("guest_four")
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    for (computer, guest) in [(mac("Theirs", keyByte: 15), true), (mac("Mine", keyByte: 16), false)] {
        let first = BotStore(computer: computer, storage: storage) { FakeRemote(.connecting) }
        await first.cacheReady()
        first.hello = try hello(guest: guest)
        first.saveCache()
        first.retire()

        let next = BotStore(computer: computer, storage: storage) { FakeRemote(.connecting) }
        await next.cacheReady()
        #expect(next.isOwner == !guest)
        next.retire()
    }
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

@MainActor @Test func theCloudsListSetsTheRole() async throws {
    let (storage, suite) = context("guest_five")
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    // Listed as member with no token here, and listed as owner though an old token is still kept.
    let theirs = mac("Theirs", keyByte: 17), back = mac("Mine again", keyByte: 18)
    storage.computers = [theirs, back]
    let listed = #"{"computers":[{"computerId":"\#(theirs.id)","name":"Theirs","signKey":"\#(theirs.signKey)","role":"member"},{"computerId":"\#(back.id)","name":"Mine again","signKey":"\#(back.signKey)","role":"owner"}]}"#
    AccountListStub.body = Data(listed.utf8)
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [AccountListStub.self]
    let cloud = CloudClient(baseURL: URL(string: "https://cloud.example.dev")!, identity: nil, session: URLSession(configuration: config)) { "jwt" }
    let tokens = Tokens()
    tokens.invites[back.id] = invite
    let all = accounts(storage, cloud: cloud, tokens: tokens)
    defer { all.retire() }

    await all.refreshCloud()

    #expect(all.store(for: theirs.id)?.isOwner == false)
    #expect(all.store(for: back.id)?.isOwner == true)
}

@Test func onlyTheOwnerGetsALiveActivity() {
    #expect(LiveActivityGate.follows(isOwner: true))
    #expect(!LiveActivityGate.follows(isOwner: false))
}
