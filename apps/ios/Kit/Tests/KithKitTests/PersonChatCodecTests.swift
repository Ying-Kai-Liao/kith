import CryptoKit
import Foundation
import Testing
@testable import KithKit

private func identity() -> DeviceIdentity {
    DeviceIdentity(signing: .init(), push: .init(), box: .init())
}

private func listed(_ id: DeviceIdentity, user: String) throws -> DirectoryDevice {
    let reg = try #require(try id.boxRegistration(userId: user))
    return DirectoryDevice(userId: user, key: id.publicKey, boxKey: reg.boxKey, boxSig: reg.boxSig, platform: "ios", name: "x", addedAt: 1)
}

@Test func theBoxRegistrationIsSignedByTheDeviceKeyUnderTheAccount() throws {
    let id = identity()
    let reg = try #require(try id.boxRegistration(userId: "user_a"))
    let ok = PersonChatCrypto.verifyBoxSig(signPub: id.deviceKey, userId: "user_a", boxPub: try #require(Data(base64URL: reg.boxKey)),
                                           sig: try #require(Data(base64URL: reg.boxSig)))
    #expect(ok)
    let other = PersonChatCrypto.verifyBoxSig(signPub: id.deviceKey, userId: "user_b", boxPub: try #require(Data(base64URL: reg.boxKey)),
                                              sig: try #require(Data(base64URL: reg.boxSig)))
    #expect(!other)
}

@Test func anIdentityWithoutABoxKeyRegistersNone() throws {
    let id = DeviceIdentity(signing: .init(), push: .init())
    #expect(try id.boxRegistration(userId: "user_a") == nil)
}

/// What the inbox gives a device: its own entry and the hash of everyone's, never the full list.
@Test func aMessageSealedToTwoDevicesOpensOnEachFromTheInboxRow() throws {
    let me = identity(), jas = identity()
    let dir = ContactDirectory(devices: [try listed(me, user: "user_me"), try listed(jas, user: "user_jas")], computers: [])
    let sender = PersonChatCodec(identity: me, userId: "user_me")
    let send = try sender.seal(text: "see you at the lake", ts: 42, contactId: "ct_1", epoch: 3, msgId: "pm_1", directory: dir)
    #expect(send.recipients.count == 2)

    let all = send.recipients.map { PersonChatCrypto.Recipient(r: $0.key, epk: Data(base64URL: $0.epk)!, wrap: Data(base64URL: $0.wrap)!) }
    let rhash = PersonChatCrypto.rhash(all).base64URL
    for (id, userId) in [(jas, "user_jas"), (me, "user_me")] {
        let mine = try #require(send.recipients.first { $0.key == id.publicKey })
        let row = PcInboxItem(msgId: "pm_1", contactId: "ct_1", epoch: 3, senderUserId: "user_me", senderKey: me.publicKey, ct: send.ct, sig: send.sig,
                              epk: mine.epk, wrap: mine.wrap, recipientsHash: rhash, createdAt: 9)
        let body = try PersonChatCodec(identity: id, userId: userId).open(row, directory: dir)
        #expect(body == PersonChatBody(text: "see you at the lake", ts: 42))
    }
}

@Test func aSenderOutsideTheDirectoryIsRefused() throws {
    let me = identity(), jas = identity(), stranger = identity()
    let dir = ContactDirectory(devices: [try listed(me, user: "user_me"), try listed(jas, user: "user_jas")], computers: [])
    let send = try PersonChatCodec(identity: me, userId: "user_me").seal(text: "hi", ts: 1, contactId: "ct_1", epoch: 1, msgId: "pm_1", directory: dir)
    let mine = try #require(send.recipients.first { $0.key == jas.publicKey })
    let all = send.recipients.map { PersonChatCrypto.Recipient(r: $0.key, epk: Data(base64URL: $0.epk)!, wrap: Data(base64URL: $0.wrap)!) }
    let row = PcInboxItem(msgId: "pm_1", contactId: "ct_1", epoch: 1, senderUserId: "user_me", senderKey: me.publicKey, ct: send.ct, sig: send.sig,
                          epk: mine.epk, wrap: mine.wrap, recipientsHash: PersonChatCrypto.rhash(all).base64URL, createdAt: 9)
    let without = ContactDirectory(devices: [try listed(stranger, user: "user_me")], computers: [])
    #expect(throws: PersonChatCrypto.Failure.notInDirectory) { try PersonChatCodec(identity: jas, userId: "user_jas").open(row, directory: without) }
}

@Test func aDeviceWhoseBoxKeyIsNotVouchedForIsNeverSealedTo() throws {
    let me = identity(), jas = identity()
    var bad = try listed(jas, user: "user_jas")
    bad.boxSig = try listed(me, user: "user_me").boxSig
    let dir = ContactDirectory(devices: [try listed(me, user: "user_me"), bad], computers: [])
    #expect(throws: PersonChatCodec.Failure.badBoxSig(jas.publicKey)) {
        try PersonChatCodec(identity: me, userId: "user_me").seal(text: "hi", ts: 1, contactId: "ct_1", epoch: 1, msgId: "pm_1", directory: dir)
    }
}
