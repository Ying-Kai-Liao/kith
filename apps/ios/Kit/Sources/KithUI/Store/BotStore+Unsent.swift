import KithKit
import Foundation

/// The files of a message the computer doesn't have yet.
extension BotStore {
    private var unsentStore: UnsentFiles { UnsentFiles(context: storage, computer: computer.id) }

    func keepUnsentFiles(_ files: [OutgoingFile], nonce: String) {
        guard !files.isEmpty, !DemoScreens.active else { return }
        unsentStore.keep(files.map { ($0.id.uuidString, $0.data) }, nonce: nonce)
    }

    /// The bytes of a message still on its way, for its preview: the local entry's ids are these files' own, while
    /// `deliver` uploads under fresh ones. From memory, else (after a relaunch) from disk.
    func unsentData(_ file: Attachment) -> Data? {
        if let data = outgoingFiles.values.joined().first(where: { $0.id.uuidString == file.id })?.data { return data }
        let entry = entries.all.values.joined().first {
            $0.id.hasPrefix("local-") && $0.data.attachments?.contains { $0.id == file.id } == true
        }
        guard let nonce = entry?.data.clientNonce else { return nil }
        return unsentStore.read(file.id, nonce: nonce)
    }

    /// The files a resend of this message sends: fewer than it names when some are gone.
    func unsentFiles(of entry: Entry) -> [OutgoingFile] {
        guard let nonce = entry.data.clientNonce else { return [] }
        if let files = outgoingFiles[nonce] { return files }
        return (entry.data.attachments ?? []).compactMap { file in
            guard let id = UUID(uuidString: file.id), let data = unsentStore.read(file.id, nonce: nonce) else { return nil }
            var out = OutgoingFile(name: file.name, data: data)
            out.id = id
            return out
        }
    }

    /// Delivered, discarded or wiped: the messages with these client nonces need their files no more.
    func removeUnsentFiles(nonces: Set<String>) {
        for nonce in nonces { outgoingFiles[nonce] = nil }
        unsentStore.remove(nonces: nonces)
    }

    /// Drops the files of messages that are gone: not among `kept`, and not one this launch is still sending. Only
    /// with the cached mirror in, or every message would look gone.
    func sweepUnsentFiles(keeping kept: [Entry]) {
        let nonces = kept.compactMap { $0.id.hasPrefix("local-") ? $0.data.clientNonce : nil }
        unsentStore.sweep(keeping: Set(nonces).union(outgoingFiles.keys))
    }

    /// A local entry's attachment: the computer has no upload by this id to give back.
    func isLocalUpload(_ file: Attachment, bot botId: String) -> Bool {
        entries[botId]?.contains { $0.id.hasPrefix("local-") && $0.data.attachments?.contains { $0.id == file.id } == true } == true
    }

    /// Whether a resend still has every file the message names; says so when not. They can be gone (a message from
    /// before they were kept, a full disk), and a resend without them would be another message.
    func stillHasFiles(_ files: [OutgoingFile], of entry: Entry) -> Bool {
        guard files.count < entry.data.attachments?.count ?? 0 else { return true }
        lastError = "The files are no longer on this phone. Attach the files again and send a new message."
        return false
    }
}
