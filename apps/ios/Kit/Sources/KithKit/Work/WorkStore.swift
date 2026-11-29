import Foundation
import Observation

/// One computer's Work: the items its host lists, merged by rev and never replaced by an older read.
@MainActor
@Observable
public final class WorkStore {
    public enum Phase: Equatable, Sendable {
        case idle, loading, ready
        /// Could not reach the computer and nothing is loaded.
        case offline(String)
        /// The computer is from before Work: a short "update your Mac" note, no retry.
        case needsUpdate
    }

    public private(set) var items: [String: WorkItem] = [:]
    public private(set) var doneThisWeek: [String: Int] = [:]
    public private(set) var earlier: [String: Int] = [:]
    public private(set) var phase: Phase = .idle
    /// The newest read applied so far (its host rev).
    @ObservationIgnored private(set) var floor: Int64 = 0

    @ObservationIgnored private var refetch: Task<Void, Never>?
    @ObservationIgnored private let host: @MainActor () -> (any WorkHost)?
    @ObservationIgnored private let debounce: Duration

    public init(host: @escaping @MainActor () -> (any WorkHost)?, debounce: Duration = .seconds(2)) {
        self.host = host
        self.debounce = debounce
    }

    /// Reads the list: on appear and on pull to refresh. A host without `workItems` stays "needs update" with no retry.
    public func load() async {
        guard let host = host() else {
            if items.isEmpty { phase = .offline("Not connected to your computer.") }
            return
        }
        if items.isEmpty, phase != .needsUpdate { phase = .loading }
        do {
            apply(try await host.workItems(project: nil, agent: nil))
            phase = .ready
        } catch {
            if isUnknownMethod(error) {
                phase = .needsUpdate
            } else if items.isEmpty {
                phase = .offline(error.localizedDescription)
            }
        }
    }

    /// Someone spoke in some chat: the list may have moved. Refetched at most once per quiet spell.
    public func entryArrived() {
        guard phase == .ready else { return }
        refetch?.cancel()
        let wait = debounce
        refetch = Task { [weak self] in
            try? await Task.sleep(for: wait)
            guard !Task.isCancelled else { return }
            await self?.load()
        }
    }

    /// The host's database changed: its revs mean nothing against ours.
    public func reset() {
        refetch?.cancel()
        items = [:]
        doneThisWeek = [:]
        earlier = [:]
        floor = 0
        if phase != .needsUpdate { phase = .idle }
    }

    /// A read at `rev`; older than the newest applied is stale. A newer read is the host's whole list at that rev, so an
    /// id it leaves out is gone. An equal one only refreshes the ids it lists. Either way an item keeps the copy held
    /// when that one is newer, so two overlapping reads never bring an old state back.
    func apply(_ answer: WorkAnswer) {
        guard answer.rev >= floor else { return }
        var merged = answer.rev > floor ? [:] : items
        let held = items
        for item in answer.items {
            if let old = held[item.id], old.updatedAt > item.updatedAt { merged[item.id] = old } else { merged[item.id] = item }
        }
        items = merged
        doneThisWeek = answer.doneThisWeek
        earlier = answer.earlier
        floor = answer.rev
    }
}
