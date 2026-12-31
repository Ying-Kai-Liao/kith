import Foundation

/// The files of messages the computer doesn't have yet, kept so a resend after a relaunch still has them:
/// Application Support (iOS may empty Caches), a folder per account, computer and client nonce, each file named by its
/// attachment id (the saved entry holds the names).
public struct UnsentFiles: Sendable {
    /// Shared with the mirror cache: one serial queue, so a message's files are on disk before the entry that names
    /// them, and an erase comes after every write already asked for.
    public static let queue = DispatchQueue(label: "com.yingkailiao.kith.mirror-cache", qos: .utility)

    private static var root: URL { URL.applicationSupportDirectory.appending(path: "kith-unsent") }
    private let folder: URL

    public init(context: SharedStore.Context, computer: ComputerID) {
        folder = Self.root.appending(path: context.id).appending(path: computer)
    }

    /// Writes off this thread. A failure (a full disk) is left: the sender still holds the bytes.
    public func keep(_ files: [(id: String, data: Data)], nonce: String) {
        guard !nonce.isEmpty else { return }
        let target = folder.appending(path: nonce)
        Self.queue.async {
            let manager = FileManager.default
            // A resend: these are the files already there.
            guard !files.allSatisfy({ manager.fileExists(atPath: target.appending(path: $0.id).path(percentEncoded: false)) }) else { return }
            // Under another name until whole: a kill half way must not leave a set that looks complete.
            let half = folder.appending(path: ".\(nonce).\(UUID().uuidString)")
            do {
                try manager.createDirectory(at: half, withIntermediateDirectories: true)
                var root = Self.root
                var values = URLResourceValues()
                values.isExcludedFromBackup = true
                try? root.setResourceValues(values)
                for file in files {
                    try file.data.write(to: half.appending(path: file.id), options: .completeFileProtectionUntilFirstUserAuthentication)
                }
                try? manager.removeItem(at: target)
                try manager.moveItem(at: half, to: target)
            } catch {
                try? manager.removeItem(at: half)
            }
        }
    }

    /// Mapped, not read: cheap on the main thread however large, and the bytes stay readable if the file is removed.
    public func read(_ id: String, nonce: String) -> Data? {
        guard !nonce.isEmpty, let file = UUID(uuidString: id) else { return nil }
        return try? Data(contentsOf: folder.appending(path: nonce).appending(path: file.uuidString), options: .mappedIfSafe)
    }

    public func remove(nonces: Set<String>) {
        Self.queue.async {
            for nonce in nonces where !nonce.isEmpty { try? FileManager.default.removeItem(at: folder.appending(path: nonce)) }
        }
    }

    /// Removes every message's files but these, a half-written set among them.
    public func sweep(keeping nonces: Set<String>) {
        Self.queue.async {
            let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path(percentEncoded: false))) ?? []
            for name in names where !nonces.contains(name) { try? FileManager.default.removeItem(at: folder.appending(path: name)) }
        }
    }

    /// The one folder every account's opened files used to share. They can be fetched again.
    public static func removeSharedAttachmentCache() {
        queue.async { try? FileManager.default.removeItem(at: URL.cachesDirectory.appending(path: "kith-attachments")) }
    }

    /// Waits for it: signing out leaves nothing behind.
    static func erase(_ context: SharedStore.Context) {
        queue.sync {
            try? FileManager.default.removeItem(at: root.appending(path: context.id))
            try? FileManager.default.removeItem(at: context.attachmentCache)
            try? FileManager.default.removeItem(at: PersonPhotoCache.root(context.id))
        }
        removeSharedAttachmentCache()
    }

    /// A removed computer's unsent files and mirror. Waits, so no write already asked for puts them back and the
    /// computer added again reads nothing old: retire its store first. Opened files are one folder per account, so
    /// they stay until `erase()`.
    public static func erase(_ context: SharedStore.Context, computer: ComputerID) {
        queue.sync {
            try? FileManager.default.removeItem(at: root.appending(path: context.id).appending(path: computer))
            try? FileManager.default.removeItem(at: context.mirrorCache(computer))
            try? FileManager.default.removeItem(at: PersonPhotoCache.root(context.id).appending(path: computer))
        }
    }
}

public extension SharedStore.Context {
    /// A computer's mirror, per app, context and computer (`erase()` and `UnsentFiles.erase(_:computer:)` remove it).
    func mirrorCache(_ computer: ComputerID) -> URL {
        URL.cachesDirectory.appending(path: "kith-mirror-\(Bundle.main.bundleIdentifier ?? "app")-\(id)-\(computer).json")
    }

    /// Files opened or sent, by upload id (`erase()` removes them).
    var attachmentCache: URL { URL.cachesDirectory.appending(path: "kith-attachments-\(id)") }
}
