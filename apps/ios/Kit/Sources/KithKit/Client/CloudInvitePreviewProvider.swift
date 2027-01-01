import CryptoKit
import Foundation

/// Why an invite has no preview to show. The sheet words each one; `network` is worth another try.
public enum InvitePreviewProblem: String, Error, Equatable, Sendable {
    case expired, used, cancelled
    /// No such invite, or a preview this token can't open.
    case invalid
    case network
}

/// `.used`, with what the invite was for: the person may be the one who used it, so the sheet still shows it.
public struct UsedInvite: Error, Equatable, Sendable {
    public let preview: InvitePreview?
    public init(preview: InvitePreview?) { self.preview = preview }
}

/// The real preview: asks the cloud (no sign-in) and opens the sealed answer with the token from the link.
/// The token is only ever the key material for the decryption; it is never in the request.
public struct CloudInvitePreviewProvider: InvitePreviewProvider {
    let baseURL: URL?
    let session: URLSession

    /// A nil `baseURL` (a build without a cloud) answers every ask with `.network`.
    public init(baseURL: URL?, session: URLSession = .shared) {
        self.baseURL = baseURL
        self.session = session
    }

    public func preview(for link: InviteLink) async throws -> InvitePreview {
        guard let baseURL else { throw InvitePreviewProblem.network }
        let url = baseURL.appending(path: CloudPath.invitePreview(link.computerId, link.inviteId))
        var req = URLRequest(url: url, timeoutInterval: 20)
        req.httpMethod = "GET"
        let data: Data
        let status: Int
        do {
            let (bytes, response) = try await session.data(for: req)
            data = bytes
            status = (response as? HTTPURLResponse)?.statusCode ?? 0
        } catch {
            if error is CancellationError || (error as? URLError)?.code == .cancelled { throw error }
            throw InvitePreviewProblem.network
        }
        if status == 404 || status == 400 { throw InvitePreviewProblem.invalid }
        guard (200..<300).contains(status) else { throw InvitePreviewProblem.network }
        guard let answer = try? JSONDecoder().decode(InvitePreviewAnswer.self, from: data) else { throw InvitePreviewProblem.invalid }
        return try Self.map(answer, link: link)
    }

    /// The answer's state and sealed preview as what the sheet shows.
    static func map(_ answer: InvitePreviewAnswer, link: InviteLink) throws -> InvitePreview {
        switch answer.state {
        case .live: break
        case .expired: throw InvitePreviewProblem.expired
        // A preview that won't open doesn't turn a used invite into an invalid one.
        case .used: throw UsedInvite(preview: answer.preview.flatMap { try? decrypt($0, for: link) }.map(preview(from:)))
        case .cancelled: throw InvitePreviewProblem.cancelled
        case .unknown: throw InvitePreviewProblem.invalid
        }
        guard let sealed = answer.preview else { return .minimal }
        guard let content = try? decrypt(sealed, for: link) else { throw InvitePreviewProblem.invalid }
        return preview(from: content)
    }

    // MARK: crypto (the contract's InviteSealed doc comment)

    enum DecryptFailure: Error { case badBase64, badLength, badContent }

    static func key(token: String, inviteId: String) -> SymmetricKey {
        HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: Data(token.utf8)), salt: Data(inviteId.utf8),
            info: Data("kith invite preview v1".utf8), outputByteCount: 32)
    }

    static func aad(_ link: InviteLink) -> Data { Data("\(link.computerId)/\(link.inviteId)".utf8) }

    static func decrypt(_ sealed: InviteSealed, for link: InviteLink) throws -> InvitePreviewContent {
        guard let nonce = Data(base64Encoded: sealed.nonce), let ct = Data(base64Encoded: sealed.ct) else {
            throw DecryptFailure.badBase64
        }
        guard nonce.count == 12, ct.count > 16, ct.count <= 4096 + 16 else { throw DecryptFailure.badLength }
        let box = try AES.GCM.SealedBox(
            nonce: AES.GCM.Nonce(data: nonce), ciphertext: ct.dropLast(16), tag: ct.suffix(16))
        let plain = try AES.GCM.open(box, using: key(token: link.token, inviteId: link.inviteId), authenticating: aad(link))
        guard let content = try? JSONDecoder().decode(InvitePreviewContent.self, from: plain), content.v == 1 else {
            throw DecryptFailure.badContent
        }
        return content
    }

    /// The Mac's side, for tests: seals a preview the way the contract says.
    static func seal(_ content: InvitePreviewContent, for link: InviteLink) throws -> InviteSealed {
        let plain = try JSONEncoder().encode(content)
        let nonce = AES.GCM.Nonce()
        let box = try AES.GCM.seal(plain, using: key(token: link.token, inviteId: link.inviteId), nonce: nonce, authenticating: aad(link))
        return InviteSealed(nonce: Data(nonce).base64EncodedString(), ct: (box.ciphertext + box.tag).base64EncodedString())
    }

    static func preview(from c: InvitePreviewContent) -> InvitePreview {
        InvitePreview(
            inviterName: c.ownerName, computerName: c.computerName, note: c.note,
            items: c.items.map { line in
                InvitePreviewItem(
                    kind: line.kind == .group ? .room : .agent, id: line.name, name: line.name, suitableFor: line.line,
                    level: line.level.flatMap { InvitePreviewItem.Level(rawValue: $0.rawValue) })
            },
            expiresAt: Date(timeIntervalSince1970: Double(c.expiresAt) / 1000),
            photos: c.photos)
    }
}
