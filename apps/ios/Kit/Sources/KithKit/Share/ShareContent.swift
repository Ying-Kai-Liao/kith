import AVFoundation
import Foundation
import ImageIO
import UIKit
import UniformTypeIdentifiers

/// What a share may carry to a chat.
public enum ShareLimits {
    /// The computer refuses a file larger than this (serve/host chat/uploads.rs MAX_FILE; the app's `OutgoingFile.maxSize`).
    public static let maxFileBytes: Int64 = 100 * 1024 * 1024
    public static let tooLarge = "Too large to send · up to \(maxFileBytes / 1024 / 1024) MB"
    /// The share sheet offers Kith for up to this many photos and videos (Info.plist activation rule).
    public static let maxImages = 10
    public static let maxMovies = 3
    /// The long side photos are cut down to when they have to be re-encoded: a decoded 12 MP image is ~48 MB, and the
    /// extension has ~120 MB in all.
    static let maxPixels = 3072
}

/// One photo or video in a share: copied into the App Group, or too large to send.
public struct ShareMedia: Identifiable {
    public let id = UUID()
    public var kind: ShareAttachment.Kind
    public var name: String
    public var size: Int64
    /// The copy in the App Group; nil when the original is over the limit (it is not copied at all).
    public var file: ShareAttachment?
    public var thumbnail: UIImage?
    /// A video's length in seconds.
    public var duration: TimeInterval?

    public var isTooLarge: Bool { file == nil }

    public init(kind: ShareAttachment.Kind, name: String, size: Int64, file: ShareAttachment?, thumbnail: UIImage? = nil, duration: TimeInterval? = nil) {
        self.kind = kind
        self.name = name
        self.size = size
        self.file = file
        self.thumbnail = thumbnail
        self.duration = duration
    }
}

/// The words under the preview tiles.
public enum ShareSummary {
    /// "3 photos", "1 video", "2 photos and 1 video".
    public static func countLine(_ media: [ShareMedia]) -> String {
        let photos = media.filter { $0.kind == .image }.count
        let videos = media.count - photos
        var parts: [String] = []
        if photos > 0 { parts.append("\(photos) \(photos == 1 ? "photo" : "photos")") }
        if videos > 0 { parts.append("\(videos) \(videos == 1 ? "video" : "videos")") }
        return parts.joined(separator: " and ")
    }

    /// "0:42", "1:05:09".
    public static func duration(_ seconds: TimeInterval) -> String {
        let total = max(0, Int(seconds.rounded()))
        let (h, m, s) = (total / 3600, total / 60 % 60, total % 60)
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%d:%02d", m, s)
    }

    /// A link's address as the preview shows it: the host without "www.", with the path when there is no title to lead.
    public static func domain(_ url: URL, withPath: Bool = false) -> String {
        var host = url.host() ?? url.absoluteString
        if host.hasPrefix("www.") { host.removeFirst(4) }
        guard withPath else { return host }
        let path = url.path()
        return path == "/" ? host : host + path
    }
}

/// What the host app handed over, as the composer shows it: a link and/or text and the photos and videos, which arrive
/// one by one after the sheet is up.
@Observable @MainActor
public final class ShareContent {
    public var link: URL?
    public var title: String?
    public var text: String?
    public var media: [ShareMedia] = []
    public private(set) var loading = false
    /// Names the folder the files go in, and the share when it is queued.
    public let shareId: String
    private let files: ShareFiles

    public init(shareId: String = UUID().uuidString, files: ShareFiles = .appGroup) {
        self.shareId = shareId
        self.files = files
    }

    public var isEmpty: Bool {
        link == nil && media.isEmpty && (text ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
    public var hasTooLarge: Bool { media.contains { $0.isTooLarge } }
    /// What the share would queue: nothing while files are still being copied or one is over the limit.
    public var canSend: Bool { !loading && !isEmpty && !hasTooLarge }

    /// Content that is already loaded (tests, the demo shots).
    public convenience init(link: URL? = nil, title: String? = nil, text: String? = nil, media: [ShareMedia]) {
        self.init(files: ShareFiles(root: nil))
        self.link = link
        self.title = title
        self.text = text
        self.media = media
    }

    /// Cancelled, or nothing was queued: the copies are not needed.
    public func discard() { files.remove(shareId: shareId) }

    // Main-actor isolated so the non-Sendable NSExtensionItem array never crosses actors (Swift 6 strict concurrency).
    public func load(from items: [NSExtensionItem]) async {
        loading = true
        defer { loading = false }
        title = items.compactMap { $0.attributedTitle?.string }.first
        let providers = items.flatMap { $0.attachments ?? [] }
        for provider in providers {
            if link == nil, provider.hasItemConformingToTypeIdentifier(UTType.url.identifier),
               let item = try? await provider.loadItem(forTypeIdentifier: UTType.url.identifier),
               let url = (item as? URL) ?? (item as? String).flatMap(URL.init(string:)), SharedLink.isWeb(url) {
                link = url
            }
            if text == nil, provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier),
               let item = try? await provider.loadItem(forTypeIdentifier: UTType.plainText.identifier), let text = item as? String {
                self.text = text
            }
        }
        // A link shared as plain text ("Look at this https://…").
        if link == nil, let text = text ?? items.compactMap({ $0.attributedContentText?.string }).first {
            link = SharedLink.firstURL(in: text)
            self.text = self.text ?? text
        }
        // One at a time: each copy streams file to file, and only the one thumbnail being made is in memory.
        var images = 0, movies = 0
        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.movie.identifier), movies < ShareLimits.maxMovies {
                movies += 1
                if let item = await Self.copy(provider, type: .movie, kind: .video, index: media.count, shareId: shareId, files: files) {
                    media.append(await Self.withThumbnail(item, files: files))
                }
            } else if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier), images < ShareLimits.maxImages {
                images += 1
                if let item = await Self.copy(provider, type: .image, kind: .image, index: media.count, shareId: shareId, files: files) {
                    media.append(await Self.withThumbnail(item, files: files))
                }
            }
        }
    }

    /// The small picture the tile shows, made from the copy.
    private static func withThumbnail(_ media: ShareMedia, files: ShareFiles) async -> ShareMedia {
        guard let file = media.file, let url = files.url(for: file) else { return media }
        var copy = media
        switch media.kind {
        case .image:
            copy.thumbnail = ShareStaging.imageThumbnail(url)
        case .video:
            let asset = AVURLAsset(url: url)
            copy.duration = (try? await asset.load(.duration)).map(\.seconds).flatMap { $0.isFinite ? $0 : nil }
            let generator = AVAssetImageGenerator(asset: asset)
            generator.appliesPreferredTrackTransform = true
            generator.maximumSize = CGSize(width: 720, height: 720)
            copy.thumbnail = (try? await generator.image(at: .zero)).map { UIImage(cgImage: $0.image) }
        }
        return copy
    }

    /// The provider's file is only there until its handler returns, so the copy is made inside it.
    private static func copy(_ provider: NSItemProvider, type: UTType, kind: ShareAttachment.Kind, index: Int, shareId: String,
                             files: ShareFiles) async -> ShareMedia? {
        let suggested = provider.suggestedName
        return await withCheckedContinuation { continuation in
            _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { url, _ in
                guard let url else { return continuation.resume(returning: nil) }
                continuation.resume(returning: ShareStaging.stage(source: url, suggestedName: suggested, kind: kind, index: index,
                                                                  shareId: shareId, files: files))
            }
        }
    }
}

/// Copying one shared file into the App Group without reading it into memory.
enum ShareStaging {
    private static let passThrough: Set<String> = ["jpg", "jpeg", "png", "gif"]

    static func stage(source: URL, suggestedName: String?, kind: ShareAttachment.Kind, index: Int, shareId: String, files: ShareFiles) -> ShareMedia? {
        let size = (try? source.resourceValues(forKeys: [.fileSizeKey]))?.fileSize.map(Int64.init) ?? 0
        let ext = source.pathExtension
        let shown = displayName(suggested: suggestedName, source: source, kind: kind)
        // A file over the limit is not copied: the person can't send it, and a second copy of a long video is a lot of storage.
        if size > ShareLimits.maxFileBytes && kind == .video {
            return ShareMedia(kind: kind, name: shown, size: size, file: nil)
        }
        guard let dir = files.directory(shareId: shareId) else { return nil }
        let keep = kind == .video || (passThrough.contains(ext.lowercased()) && size <= ShareLimits.maxFileBytes)
        let name = keep ? shown : (shown as NSString).deletingPathExtension + ".jpg"
        let stored = "\(index)-\(name.replacingOccurrences(of: "/", with: "-"))"
        let target = dir.appending(path: stored)
        if keep {
            do { try FileManager.default.copyItem(at: source, to: target) } catch { return nil }
        } else if !writeJPEG(from: source, to: target) {
            return nil
        }
        let written = (try? target.resourceValues(forKeys: [.fileSizeKey]))?.fileSize.map(Int64.init) ?? size
        if written > ShareLimits.maxFileBytes {
            try? FileManager.default.removeItem(at: target)
            return ShareMedia(kind: kind, name: name, size: written, file: nil)
        }
        return ShareMedia(kind: kind, name: name, size: written,
                          file: ShareAttachment(name: name, path: "\(shareId)/\(stored)", kind: kind, size: written))
    }

    private static func displayName(suggested: String?, source: URL, kind: ShareAttachment.Kind) -> String {
        let fallback = source.lastPathComponent
        guard let suggested, !suggested.isEmpty else { return fallback }
        return (suggested as NSString).pathExtension.isEmpty ? suggested + "." + source.pathExtension : suggested
    }

    /// HEIC and other formats the agents can't all read become JPEG, upright and cut down to `maxPixels`.
    private static func writeJPEG(from source: URL, to target: URL) -> Bool {
        guard let image = CGImageSourceCreateWithURL(source as CFURL, nil),
              let scaled = CGImageSourceCreateThumbnailAtIndex(image, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceCreateThumbnailWithTransform: true,
                  kCGImageSourceThumbnailMaxPixelSize: ShareLimits.maxPixels,
              ] as CFDictionary),
              let out = CGImageDestinationCreateWithURL(target as CFURL, UTType.jpeg.identifier as CFString, 1, nil) else { return false }
        CGImageDestinationAddImage(out, scaled, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        return CGImageDestinationFinalize(out)
    }

    static func imageThumbnail(_ url: URL) -> UIImage? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceCreateThumbnailWithTransform: true,
                  kCGImageSourceThumbnailMaxPixelSize: 720,
              ] as CFDictionary) else { return nil }
        return UIImage(cgImage: cg)
    }
}
