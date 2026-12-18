import Foundation

/// Person chats and contacts (phase4a-build.md §2). Every call is a signed device call: the cloud ties it to this device.
extension CloudClient {
    public func listContacts() async throws -> [Contact] {
        let res: ContactList = try await request("GET", CloudPath.listContacts, signed: true)
        return res.contacts
    }

    /// `msgId` is the sender's: sending the same one again is answered `duplicate`, never queued twice.
    public func sendPersonChat(_ contactId: String, _ message: PcSend) async throws -> PcSent {
        try await request("POST", CloudPath.sendPersonChat(contactId), body: message, signed: true)
    }

    public func pcInbox(after: String? = nil) async throws -> PcInbox {
        let path = after.map { CloudPath.pcInbox + "?after=" + $0 } ?? CloudPath.pcInbox
        return try await request("GET", path, signed: true)
    }

    public func pcAck(_ msgIds: [String]) async throws {
        let _: AckAnswer = try await request("POST", CloudPath.pcAck, body: PcAck(msgIds: msgIds), signed: true)
    }

    /// Ends the contact at the epoch the caller saw (Remove). Works while the person's computer sleeps.
    public func endContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged {
        try await request("POST", CloudPath.endContact(contactId), body: ContactEpoch(epoch: epoch), signed: true)
    }

    /// Sets (not toggles) this account's own notifications for one person chat; muted stops its pushes on every phone.
    public func setContactMute(_ contactId: String, muted: Bool) async throws -> Contact {
        try await request("POST", CloudPath.setContactMute(contactId), body: ContactMute(muted: muted), signed: true)
    }

    /// Brings an ended contact back (Undo): a native device only.
    public func undoEndContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged {
        try await request("POST", CloudPath.undoEndContact(contactId), body: ContactEpoch(epoch: epoch), signed: true)
    }

    // MARK: contact codes (people-share 2.2)

    /// This account's code and link; made on the first read and the same until `resetMyCode`.
    public func myCode() async throws -> MyCode {
        try await request("GET", CloudPath.getMyCode, signed: true)
    }

    /// Makes a new code and ends the old one. Contacts already made stay.
    public func resetMyCode() async throws -> MyCode {
        try await request("POST", CloudPath.resetMyCode, signed: true)
    }

    /// Whose code this is. One 404 for a code that is unknown, reset, this account's own, or of a pair that was removed.
    public func lookupCode(_ code: String) async throws -> CodeOwner {
        guard ContactLink.isCode(code) else { throw CloudError(status: 404, code: CloudErrorCode.notFound.rawValue) }
        return try await request("GET", CloudPath.lookupCode(code), signed: true)
    }

    /// Adds the owner of `code` as a contact (idempotent for a live pair: the same contact comes back). `epoch` is never
    /// sent from the apps yet: a pair someone removed stays removed (architect 2026-12-06).
    public func addContact(code: String, via: ContactAddVia) async throws -> Contact {
        try await request("POST", CloudPath.addContact, body: AddContact(code: code, via: via), signed: true)
    }

    private struct AckAnswer: Decodable {}
}
