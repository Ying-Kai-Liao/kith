import KithKit
import Foundation

/// The files of a message the computer doesn't have yet.
extension BotStore {
    /// The bytes of a message still on its way, for its preview: the local entry's ids are these files' own, while
    /// `deliver` uploads under fresh ones.
    func unsentData(_ file: Attachment) -> Data? {
        outgoingFiles.values.joined().first { $0.id.uuidString == file.id }?.data
    }

    /// A local entry's attachment: the computer has no upload by this id to give back.
    func isLocalUpload(_ file: Attachment, bot botId: String) -> Bool {
        entries[botId]?.contains { $0.id.hasPrefix("local-") && $0.data.attachments?.contains { $0.id == file.id } == true } == true
    }

    /// Whether a resend still has every file the message names; says so when not. The bytes live in memory only: after
    /// a relaunch they are gone, and a resend without them would be another message.
    func stillHasFiles(_ files: [OutgoingFile], of entry: Entry) -> Bool {
        guard files.count < entry.data.attachments?.count ?? 0 else { return true }
        lastError = "The files are no longer on this phone. Attach the files again and send a new message."
        return false
    }
}
