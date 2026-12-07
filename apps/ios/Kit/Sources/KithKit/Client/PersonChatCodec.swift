import CryptoKit
import Foundation

/// What a person-chat message says once opened.
public struct PersonChatBody: Equatable, Sendable {
    public var text: String
    /// Milliseconds since 1970, the sender's clock.
    public var ts: Int64
    /// What the sealed body claims: an agent of the sender's wrote this, or the host wrote this line. Not yet trusted:
    /// `trustedAuthor` and `trustedSystem` keep one only when its `ofUser` is the account that sealed the message.
    public var author: HostContract.PersonChatAuthor?
    public var system: HostContract.PersonChatSystem?
    /// The same `system` slot when it carries a sharing event (contactAdded, agentShared, ...): see `trustedShare`.
    public var share: HostContract.ShareSystemEvent?
    public init(text: String, ts: Int64, author: HostContract.PersonChatAuthor? = nil, system: HostContract.PersonChatSystem? = nil,
                share: HostContract.ShareSystemEvent? = nil) {
        (self.text, self.ts, self.author, self.system, self.share) = (text, ts, author, system, share)
    }

    /// The agent author, only when it says it is of the account that sealed this message (as the host does): an agent's
    /// reply is the owner's, so the other person's message can't pass as one.
    public func trustedAuthor(sender: String) -> HostContract.PersonChatAuthor? { author.flatMap { $0.ofUser == sender ? $0 : nil } }
    public func trustedSystem(sender: String) -> HostContract.PersonChatSystem? { system.flatMap { $0.ofUser == sender ? $0 : nil } }
    /// A sharing event, only when it says it is of the account that sealed this message (a contactAdded line speaks for its adder only).
    public func trustedShare(sender: String) -> HostContract.ShareSystemEvent? { share.flatMap { $0.ofUser == sender ? $0 : nil } }
}

/// Seals and opens person-chat messages for this device (phase4a-build.md §3): `PersonChatCrypto` plus this device's keys
/// and the contact's directory. Text only in 4a.
public struct PersonChatCodec: Sendable {
    public enum Failure: Error, Equatable, Sendable {
        /// This device has no box key: it isn't a recipient and can't read person chats.
        case noBoxKey
        /// A device in the directory whose box key its own device key doesn't vouch for: never sealed to.
        case badBoxSig(String)
        case badBody
    }

    let identity: DeviceIdentity
    /// This account's user id, the one box_sig is signed under.
    public let userId: String

    public init(identity: DeviceIdentity, userId: String) {
        self.identity = identity
        self.userId = userId
    }

    /// This device's key as the directory lists it.
    public var deviceKey: String { identity.publicKey }
    public var hasBoxKey: Bool { identity.box != nil }

    private struct Plain: Codable {
        var v = 1
        var text: String
        var ts: Int64
        /// Only an agent's reply or a line the host wrote carries these; a message from a person has neither.
        var author: HostContract.PersonChatAuthor?
        var system: HostContract.PersonChatSystem?
        /// A sharing event rides the same `system` key; the two shapes are told apart by what decodes.
        var share: HostContract.ShareSystemEvent?

        enum CodingKeys: String, CodingKey { case v, text, ts, author, system }

        init(text: String, ts: Int64, author: HostContract.PersonChatAuthor? = nil, system: HostContract.PersonChatSystem? = nil,
             share: HostContract.ShareSystemEvent? = nil) {
            (self.text, self.ts, self.author, self.system, self.share) = (text, ts, author, system, share)
        }

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            v = (try? c.decode(Int.self, forKey: .v)) ?? 1
            text = try c.decode(String.self, forKey: .text)
            ts = try c.decode(Int64.self, forKey: .ts)
            author = try c.decodeIfPresent(HostContract.PersonChatAuthor.self, forKey: .author)
            system = try? c.decodeIfPresent(HostContract.PersonChatSystem.self, forKey: .system)
            share = try? c.decodeIfPresent(HostContract.ShareSystemEvent.self, forKey: .system)
        }

        func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(v, forKey: .v)
            try c.encode(text, forKey: .text)
            try c.encode(ts, forKey: .ts)
            try c.encodeIfPresent(author, forKey: .author)
            if let share { try c.encode(share, forKey: .system) } else { try c.encodeIfPresent(system, forKey: .system) }
        }
    }

    public func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory) throws -> PcSend {
        try seal(Plain(text: text, ts: ts), contactId: contactId, epoch: epoch, msgId: msgId, directory: directory)
    }

    /// A message whose `system` slot carries a sharing event (`text` is the fallback an older app shows).
    public func seal(text: String, ts: Int64, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory,
                     share: HostContract.ShareSystemEvent) throws -> PcSend {
        try seal(Plain(text: text, ts: ts, share: share), contactId: contactId, epoch: epoch, msgId: msgId, directory: directory)
    }

    private func seal(_ message: Plain, contactId: String, epoch: Int64, msgId: String, directory: ContactDirectory) throws -> PcSend {
        var to: [PersonChatCrypto.SealTo] = []
        for d in directory.devices {
            guard let signPub = Data(base64URL: d.key), let boxPub = Data(base64URL: d.boxKey), let sig = Data(base64URL: d.boxSig),
                  PersonChatCrypto.verifyBoxSig(signPub: signPub, userId: d.userId, boxPub: boxPub, sig: sig)
            else { throw Failure.badBoxSig(d.key) }
            to.append(.init(r: d.key, boxPub: boxPub))
        }
        for c in directory.computers {
            guard let boxPub = Data(base64URL: c.boxKey) else { throw Failure.badBoxSig("computer:\(c.computerId)") }
            to.append(.init(r: "computer:\(c.computerId)", boxPub: boxPub))
        }
        let plain = try JSONEncoder().encode(message)
        let env = try PersonChatCrypto.seal(plaintext: plain, contactId: contactId, epoch: UInt64(epoch), msgId: msgId, to: to,
                                            senderPublicKey: identity.deviceKey, sign: { try identity.sign($0) })
        return PcSend(msgId: msgId, epoch: epoch, ct: env.ct.base64URL, sig: env.sig.base64URL,
                      recipients: env.recipients.map { PcRecipient(key: $0.r, epk: $0.epk.base64URL, wrap: $0.wrap.base64URL) })
    }

    /// Opens one inbox row. `directory` is the freshest one known for the contact; the sender must be in it.
    public func open(_ item: PcInboxItem, directory: ContactDirectory?) throws -> PersonChatBody {
        guard let box = identity.box else { throw Failure.noBoxKey }
        guard let ct = Data(base64URL: item.ct), let sig = Data(base64URL: item.sig), let epk = Data(base64URL: item.epk),
              let wrap = Data(base64URL: item.wrap), let rhash = Data(base64URL: item.recipientsHash), item.epoch >= 0
        else { throw PersonChatCrypto.Failure.badCiphertext }
        let senders = (directory?.devices.filter { $0.userId == item.senderUserId }.map(\.key) ?? [])
            + (directory?.computers.filter { $0.userId == item.senderUserId }.map(\.signKey) ?? [])
        let env = PersonChatCrypto.Envelope(contactId: item.contactId, epoch: UInt64(item.epoch), msgId: item.msgId, senderKey: item.senderKey,
                                            ct: ct, sig: sig, rhash: rhash, recipients: [.init(r: deviceKey, epk: epk, wrap: wrap)])
        let body = try PersonChatCrypto.open(env, as: deviceKey, boxSecret: box, directory: senders)
        return try Self.decodeBody(body)
    }

    static func decodeBody(_ body: Data) throws -> PersonChatBody {
        guard let plain = try? JSONDecoder().decode(Plain.self, from: body) else { throw Failure.badBody }
        return PersonChatBody(text: plain.text, ts: plain.ts, author: plain.author, system: plain.system, share: plain.share)
    }

    /// For the Notification Service Extension: opens the inbox row a person-chat push carries (`data.pc`) with this
    /// context's box key from the shared Keychain, with no network call. The extension has no directory, so the sender key
    /// is taken as the row names it; the signature still has to verify under it and the wrap is bound to this device, and
    /// the app opens and checks the same row against the real directory when it collects. Never creates keys; nil when
    /// anything doesn't check out, and the generic alert stays.
    public static func openPush(_ pc: [AnyHashable: Any], contextID: String) -> PersonChatBody? {
        guard JSONSerialization.isValidJSONObject(pc), let json = try? JSONSerialization.data(withJSONObject: pc),
              let item = try? JSONDecoder().decode(PcInboxItem.self, from: json),
              let rawBox = try? Keychain.read(service: DeviceIdentity.boxService, account: contextID),
              let box = try? Curve25519.KeyAgreement.PrivateKey(rawRepresentation: rawBox),
              let rawSign = try? Keychain.read(service: DeviceIdentity.deviceService, account: contextID),
              let signing = try? Curve25519.Signing.PrivateKey(rawRepresentation: rawSign),
              let ct = Data(base64URL: item.ct), let sig = Data(base64URL: item.sig), let epk = Data(base64URL: item.epk),
              let wrap = Data(base64URL: item.wrap), let rhash = Data(base64URL: item.recipientsHash), item.epoch >= 0
        else { return nil }
        let me = signing.publicKey.rawRepresentation.base64URL
        let env = PersonChatCrypto.Envelope(contactId: item.contactId, epoch: UInt64(item.epoch), msgId: item.msgId, senderKey: item.senderKey,
                                            ct: ct, sig: sig, rhash: rhash, recipients: [.init(r: me, epk: epk, wrap: wrap)])
        guard let body = try? PersonChatCrypto.open(env, as: me, boxSecret: box, directory: [item.senderKey]) else { return nil }
        return try? decodeBody(body)
    }
}
