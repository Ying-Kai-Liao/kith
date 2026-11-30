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

    /// Brings an ended contact back (Undo): a native device only.
    public func undoEndContact(_ contactId: String, epoch: Int64) async throws -> ContactChanged {
        try await request("POST", CloudPath.undoEndContact(contactId), body: ContactEpoch(epoch: epoch), signed: true)
    }

    private struct AckAnswer: Decodable {}
}
