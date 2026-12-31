import CryptoKit
import Foundation
import Testing
@testable import KithKit

private let link = InviteLink(computerId: "comp_1", inviteId: "inv_1", token: String(repeating: "a", count: 43))

private let content = InvitePreviewContent(
    v: 1, ownerName: "Kai", computerName: "Kai's Mac mini", note: "Welcome", expiresAt: 1_800_000_000_000,
    items: [
        InvitePreviewLine(kind: .agent, name: "Finance", level: .ask, line: "Budgets and receipts"),
        InvitePreviewLine(kind: .group, name: "Family", line: "Shared plans"),
    ])

@Test func sealedPreviewOpensWithTheSameToken() throws {
    let sealed = try CloudInvitePreviewProvider.seal(content, for: link)
    #expect(try CloudInvitePreviewProvider.decrypt(sealed, for: link) == content)
    let preview = try CloudInvitePreviewProvider.map(InvitePreviewAnswer(state: .live, preview: sealed), link: link)
    #expect(preview.inviterName == "Kai")
    #expect(preview.items.map(\.kind) == [.agent, .room])
    #expect(preview.items[0].level?.label == "Can ask")
    #expect(preview.items[1].level == nil)
    #expect(preview.expiresAt == Date(timeIntervalSince1970: 1_800_000_000))
}

@Test func previewKeepsWhetherPhotosWork() throws {
    for photos in [true, false, nil] as [Bool?] {
        var sent = content
        sent.photos = photos
        let sealed = try CloudInvitePreviewProvider.seal(sent, for: link)
        let preview = try CloudInvitePreviewProvider.map(InvitePreviewAnswer(state: .live, preview: sealed), link: link)
        #expect(preview.photos == photos)
    }
}

/// The contract's recipe written out by hand, so the helper can't agree with itself by mistake.
@Test func knownAnswerFollowsTheContract() throws {
    let key = HKDF<SHA256>.deriveKey(
        inputKeyMaterial: SymmetricKey(data: Data(link.token.utf8)), salt: Data("inv_1".utf8),
        info: Data("kith invite preview v1".utf8), outputByteCount: 32)
    let nonce = try AES.GCM.Nonce(data: Data(repeating: 7, count: 12))
    let box = try AES.GCM.seal(JSONEncoder().encode(content), using: key, nonce: nonce, authenticating: Data("comp_1/inv_1".utf8))
    let sealed = InviteSealed(nonce: Data(repeating: 7, count: 12).base64EncodedString(), ct: (box.ciphertext + box.tag).base64EncodedString())
    #expect(try CloudInvitePreviewProvider.decrypt(sealed, for: link) == content)
}

@Test func aWrongTokenOrWrongInviteFails() throws {
    let sealed = try CloudInvitePreviewProvider.seal(content, for: link)
    let wrongToken = InviteLink(computerId: "comp_1", inviteId: "inv_1", token: String(repeating: "b", count: 43))
    let otherComputer = InviteLink(computerId: "comp_2", inviteId: "inv_1", token: link.token)
    #expect(throws: (any Error).self) { try CloudInvitePreviewProvider.decrypt(sealed, for: wrongToken) }
    #expect(throws: (any Error).self) { try CloudInvitePreviewProvider.decrypt(sealed, for: otherComputer) }
    #expect(throws: InvitePreviewProblem.invalid) {
        try CloudInvitePreviewProvider.map(InvitePreviewAnswer(state: .live, preview: sealed), link: wrongToken)
    }
}

@Test func garbageNeverCrashes() {
    for sealed in [InviteSealed(nonce: "!!", ct: "!!"), InviteSealed(nonce: "AAAA", ct: "AAAA"), InviteSealed(nonce: "", ct: "")] {
        #expect(throws: (any Error).self) { try CloudInvitePreviewProvider.decrypt(sealed, for: link) }
    }
}

@Test func eachStateMaps() throws {
    let sealed = try CloudInvitePreviewProvider.seal(content, for: link)
    let live = try CloudInvitePreviewProvider.map(InvitePreviewAnswer(state: .live), link: link)
    #expect(live == .minimal)
    #expect(live.items.isEmpty)
    #expect(throws: UsedInvite(preview: nil)) { try CloudInvitePreviewProvider.map(InvitePreviewAnswer(state: .used), link: link) }
    // The cloud still sends a used invite's preview: it is kept, and one that won't open doesn't change the answer.
    #expect(throws: UsedInvite(preview: CloudInvitePreviewProvider.preview(from: content))) {
        try CloudInvitePreviewProvider.map(InvitePreviewAnswer(state: .used, preview: sealed), link: link)
    }
    #expect(throws: UsedInvite(preview: nil)) {
        try CloudInvitePreviewProvider.map(InvitePreviewAnswer(state: .used, preview: sealed), link: InviteLink(computerId: "comp_2", inviteId: "inv_1", token: link.token))
    }
    for (state, problem) in [(InviteState.expired, InvitePreviewProblem.expired), (.cancelled, .cancelled)] {
        #expect(throws: problem) { try CloudInvitePreviewProvider.map(InvitePreviewAnswer(state: state), link: link) }
    }
}

private final class StubProtocol: URLProtocol, @unchecked Sendable {
    nonisolated(unsafe) static var handler: (@Sendable (URLRequest) throws -> (Int, Data))?
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        do {
            let (status, body) = try Self.handler!(request)
            let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil, headerFields: nil)!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: body)
            client?.urlProtocolDidFinishLoading(self)
        } catch {
            client?.urlProtocol(self, didFailWithError: error)
        }
    }
    override func stopLoading() {}
}

@Suite(.serialized) struct CloudInvitePreviewRequests {
    private func provider() -> CloudInvitePreviewProvider {
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [StubProtocol.self]
        return CloudInvitePreviewProvider(baseURL: URL(string: "https://cloud.example")!, session: URLSession(configuration: config))
    }

    @Test func requestIsPlainAndNeverCarriesTheToken() async throws {
        let seen = LockedBox<URLRequest?>(nil)
        StubProtocol.handler = { req in
            seen.value = req
            return (200, Data(#"{"state":"live","preview":null}"#.utf8))
        }
        let preview = try await provider().preview(for: link)
        #expect(preview == .minimal)
        let req = try #require(seen.value)
        #expect(req.url?.path == "/v1/invites/comp_1/inv_1/preview")
        #expect(req.httpMethod == "GET")
        #expect(req.value(forHTTPHeaderField: "Authorization") == nil)
        #expect(!(req.url?.absoluteString.contains(link.token) ?? true))
    }

    @Test func notFoundIsInvalidAndFailuresAreRetryable() async throws {
        StubProtocol.handler = { _ in (404, Data()) }
        await #expect(throws: InvitePreviewProblem.invalid) { try await provider().preview(for: link) }
        StubProtocol.handler = { _ in (503, Data()) }
        await #expect(throws: InvitePreviewProblem.network) { try await provider().preview(for: link) }
        StubProtocol.handler = { _ in throw URLError(.notConnectedToInternet) }
        await #expect(throws: InvitePreviewProblem.network) { try await provider().preview(for: link) }
    }
}

private final class LockedBox<T>: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: T
    init(_ value: T) { stored = value }
    var value: T {
        get { lock.withLock { stored } }
        set { lock.withLock { stored = newValue } }
    }
}
