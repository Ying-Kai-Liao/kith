import KithKit
import Observation
import UIKit

/// Which photo: its hash, and what `roomPhoto` is asked with (no `key` for the owner).
public struct PersonPhotoRef: Equatable, Sendable {
    public var hash: String
    public var room: String
    public var key: String?

    public init(hash: String, room: String, key: String? = nil) {
        self.hash = hash
        self.room = room
        self.key = key
    }
}

/// One computer's faces on screen: the disk cache behind a small one of images decoded at the sizes drawn.
@MainActor
@Observable
public final class PersonPhotos {
    /// Moves when a failed photo may be asked for again.
    public private(set) var epoch = 0
    @ObservationIgnored let cache: PersonPhotoCache
    @ObservationIgnored private let fetch: @MainActor (PersonPhotoRef) async throws -> (type: String, data: String)
    @ObservationIgnored private let images = NSCache<NSString, UIImage>()
    #if DEBUG
    /// The demo screens' drawn pictures, by hash.
    @ObservationIgnored var demo: [String: UIImage] = [:]
    #endif

    init(cache: PersonPhotoCache, fetch: @escaping @MainActor (PersonPhotoRef) async throws -> (type: String, data: String)) {
        self.cache = cache
        self.fetch = fetch
    }

    func ready(_ ref: PersonPhotoRef, pixels: Int) -> UIImage? {
        #if DEBUG
        if let image = demo[ref.hash] { return image }
        #endif
        return images.object(forKey: "\(ref.hash)@\(pixels)" as NSString)
    }

    func image(_ ref: PersonPhotoRef, pixels: Int) async -> UIImage? {
        if let ready = ready(ref, pixels: pixels) { return ready }
        let fetch = fetch
        let data = await cache.data(hash: ref.hash, request: "\(ref.hash)/\(ref.room)/\(ref.key ?? "")") {
            try await fetch(ref)
        }
        guard let data else { return nil }
        guard let image = await Task.detached(priority: .userInitiated, operation: { PersonPhotoCache.thumbnail(data, pixels: pixels) }).value else { return nil }
        images.setObject(image, forKey: "\(ref.hash)@\(pixels)" as NSString)
        return image
    }

    func keep(only hashes: Set<String>) {
        Task { await cache.keep(only: hashes) }
    }

    func retry() {
        Task {
            await cache.retry()
            epoch += 1
        }
    }

    func wipe() {
        images.removeAllObjects()
        Task { await cache.wipe() }
    }

    func close() { cache.close() }
}
