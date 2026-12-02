import Foundation
import Observation

/// One topic's room: the entries `topicEntries` lists, oldest first, merged by id with the live ones the chat store
/// hears. The newest page loads first; earlier pages come on request.
@MainActor
@Observable
public final class RoomStore {
    public enum Phase: Equatable, Sendable {
        case loading, ready
        case failed(String)
    }

    public static let pageSize = 60
    /// Entries asked for per page; the demos use a small one to show paging.
    private let limit: Int

    public let topicId: String
    public private(set) var entries: [Entry] = []
    public private(set) var phase: Phase = .loading
    /// An earlier page may exist (the last page came back full).
    public private(set) var hasEarlier = false
    public private(set) var loadingEarlier = false

    @ObservationIgnored private let host: @MainActor () -> (any TopicHost)?

    public init(topicId: String, pageSize: Int = RoomStore.pageSize, host: @escaping @MainActor () -> (any TopicHost)?) {
        self.topicId = topicId
        self.limit = pageSize
        self.host = host
    }

    /// The newest page; a reload keeps what is held and adds what is new.
    public func load() async {
        guard let host = host() else {
            if entries.isEmpty { phase = .failed("Not connected to your computer.") }
            return
        }
        do {
            let page = try await host.topicEntries(topicId: topicId, before: nil, limit: limit)
            // Only a first load decides whether earlier pages exist; a reload must not hide a page already shown.
            if entries.isEmpty { hasEarlier = page.count >= limit }
            merge(page)
            phase = .ready
        } catch {
            if entries.isEmpty { phase = .failed(error.localizedDescription) }
        }
    }

    /// The page before the oldest entry held.
    public func loadEarlier() async {
        guard hasEarlier, !loadingEarlier, let host = host(), let oldest = entries.map(\.seq).filter({ $0 > 0 && $0 != Int64.max }).min() else { return }
        loadingEarlier = true
        defer { loadingEarlier = false }
        do {
            let page = try await host.topicEntries(topicId: topicId, before: oldest, limit: limit)
            hasEarlier = page.count >= limit
            merge(page)
        } catch {
            // Stays where it is: the "Earlier" line is still there to press again.
        }
    }

    /// Entries heard live (or sent from here): each by id, the newer revision winning.
    public func merge(_ incoming: [Entry]) {
        guard !incoming.isEmpty else { return }
        var byId = Dictionary(entries.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        for e in incoming {
            if let old = byId[e.id], old.rev > e.rev { continue }
            byId[e.id] = e
        }
        entries = byId.values.sorted { ($0.createdAt, $0.seq) < ($1.createdAt, $1.seq) }
    }
}
