import Foundation

/// A photo or video the share extension copied into the App Group for the app to send.
public struct ShareAttachment: Codable, Hashable, Sendable {
    public enum Kind: String, Codable, Sendable { case image, video }

    /// What the chat shows for it.
    public var name: String
    /// Where it is, relative to `ShareFiles.root`.
    public var path: String
    public var kind: Kind
    public var size: Int64

    public init(name: String, path: String, kind: Kind, size: Int64) {
        self.name = name
        self.path = path
        self.kind = kind
        self.size = size
    }
}

/// The App Group folder shares keep their files in: one folder per share, named by the share's id.
/// A file is reached by its path under `root`, never by an absolute URL (the container's path changes between installs).
public struct ShareFiles: Sendable {
    public let root: URL?

    public init(root: URL?) { self.root = root }

    public static var appGroup: ShareFiles {
        ShareFiles(root: FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: SharedStore.appGroup)?
            .appending(path: "Shares", directoryHint: .isDirectory))
    }

    /// The folder for one share's files, made when asked.
    public func directory(shareId: String) -> URL? {
        guard let dir = root?.appending(path: shareId, directoryHint: .isDirectory) else { return nil }
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    /// Where a queued file is now; nil when it is gone or its path leaves the folder.
    public func url(for file: ShareAttachment) -> URL? {
        guard let root, !file.path.contains(".."), !file.path.hasPrefix("/") else { return nil }
        let url = root.appending(path: file.path)
        return FileManager.default.fileExists(atPath: url.path()) ? url : nil
    }

    public func remove(shareId: String) {
        guard !shareId.isEmpty, !shareId.contains("/"), !shareId.contains(".."), let root else { return }
        try? FileManager.default.removeItem(at: root.appending(path: shareId, directoryHint: .isDirectory))
    }

    /// Folders nobody queued (the extension was killed after copying) go once they are older than any share can be,
    /// so a folder that another account's queued share still names is never touched.
    public func removeStale(now: Date = .now) {
        guard let root, let names = try? FileManager.default.contentsOfDirectory(atPath: root.path()) else { return }
        for name in names {
            let url = root.appending(path: name)
            let modified = (try? url.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate
            if let modified, now.timeIntervalSince(modified) > PendingShare.lifetime + 24 * 3600 {
                try? FileManager.default.removeItem(at: url)
            }
        }
    }
}
