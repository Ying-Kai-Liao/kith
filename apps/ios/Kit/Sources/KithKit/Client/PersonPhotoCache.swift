import CryptoKit
import Foundation
import ImageIO
import UIKit
import os

/// Profile photos of the people in one computer's rooms, kept by hash for one signed-in account. In Caches, so never
/// backed up. A photo is kept only while some member list names its hash; signing out and removing the computer delete
/// the folder (`SharedStore.Context.erase`, `UnsentFiles.erase`).
public actor PersonPhotoCache {
    /// The host's `roomPhoto` answer.
    public typealias Fetch = @Sendable () async throws -> (type: String, data: String)

    public static let maxBytes = 100 * 1024

    public static func root(_ contextID: String) -> URL { URL.cachesDirectory.appending(path: "kith-photos-\(contextID)") }

    private let folder: URL
    private var inFlight: [String: Task<Data?, Never>] = [:]
    /// Requests that failed or were refused: not asked again until `retry`.
    private var failed: Set<String> = []
    /// The hashes the last member lists named; nil before the first one was read.
    private var named: Set<String>?
    /// Set from outside the actor, so no write lands after the folder was deleted.
    private nonisolated let closed = OSAllocatedUnfairLock(initialState: false)

    public init(folder: URL) { self.folder = folder }

    public init(context: SharedStore.Context, computer: ComputerID) {
        folder = Self.root(context.id).appending(path: computer)
    }

    /// The photo's bytes: from disk, else one request however many ask. Nil means draw the face.
    public func data(hash: String, request: String, fetch: @escaping Fetch) async -> Data? {
        guard Self.isHash(hash), !closed.withLock({ $0 }) else { return nil }
        if let kept = try? Data(contentsOf: folder.appending(path: hash)) { return kept }
        if let running = inFlight[hash] { return await running.value }
        guard !failed.contains(request) else { return nil }
        let task = Task<Data?, Never> {
            guard let answer = try? await fetch() else { return nil }
            return Self.checked(type: answer.type, data: answer.data, hash: hash)
        }
        inFlight[hash] = task
        let data = await task.value
        inFlight[hash] = nil
        guard let data else {
            failed.insert(request)
            return nil
        }
        // Dropped while it was on its way: not kept, and not drawn.
        if let named, !named.contains(hash) { return nil }
        write(data, hash)
        return data
    }

    private func write(_ data: Data, _ hash: String) {
        closed.withLock { closed in
            guard !closed else { return }
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try? data.write(to: folder.appending(path: hash), options: .atomic)
        }
    }

    /// The member lists were read: what none of them names goes.
    public func keep(only hashes: Set<String>) {
        named = hashes
        for file in (try? FileManager.default.contentsOfDirectory(atPath: folder.path(percentEncoded: false))) ?? [] where !hashes.contains(file) {
            try? FileManager.default.removeItem(at: folder.appending(path: file))
        }
    }

    /// A new connection: what failed may work now.
    public func retry() { failed = [] }

    public func wipe() {
        named = nil
        failed = []
        try? FileManager.default.removeItem(at: folder)
    }

    /// The store is retired: nothing is written after this returns.
    public nonisolated func close() { closed.withLock { $0 = true } }

    /// A SHA-256 in hex, which is also a safe file name.
    public static func isHash(_ hash: String) -> Bool {
        hash.utf8.count == 64 && hash.allSatisfy { $0.isHexDigit }
    }

    /// The bytes of an answer: JPEG, PNG or WebP by what they are and what they say, at most 100 KB, and the hash asked for.
    public static func checked(type: String, data: String, hash: String) -> Data? {
        // Longer than 100 KB can be in base64 is not decoded at all.
        guard data.utf8.count <= (maxBytes + 2) / 3 * 4 else { return nil }
        var text = data.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        text += String(repeating: "=", count: (4 - text.count % 4) % 4)
        guard let bytes = Data(base64Encoded: text), bytes.count <= maxBytes, kind(of: bytes) == type,
              SHA256.hash(data: bytes).map({ String(format: "%02x", $0) }).joined() == hash.lowercased() else { return nil }
        return bytes
    }

    static func kind(of data: Data) -> String? {
        let head = [UInt8](data.prefix(12))
        if head.starts(with: [0xFF, 0xD8, 0xFF]) { return "image/jpeg" }
        if head.starts(with: [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) { return "image/png" }
        if head.count == 12, head.starts(with: Array("RIFF".utf8)), Array(head[8...]) == Array("WEBP".utf8) { return "image/webp" }
        return nil
    }

    /// Decoded at the size it is drawn (the short side fills `pixels`), honouring the EXIF orientation. Call off the main actor.
    public static func thumbnail(_ data: Data, pixels: Int) -> UIImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int, let height = properties[kCGImagePropertyPixelHeight] as? Int,
              width > 0, height > 0 else { return nil }
        let long = max(width, height), short = min(width, height)
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: min(long, Int((Double(pixels) * Double(long) / Double(short)).rounded(.up))),
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary).map { UIImage(cgImage: $0) }
    }
}
