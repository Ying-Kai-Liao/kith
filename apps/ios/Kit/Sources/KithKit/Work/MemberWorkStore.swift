import Foundation
import Observation

/// What the invited person's Work asks of one computer: `memberWork`. A host from before it answers "unknown method".
public protocol MemberWorkHost: Sendable {
    func memberWork() async throws -> [HostContract.MemberWorkTopic]
}

extension HostClient: MemberWorkHost {
    public func memberWork() async throws -> [HostContract.MemberWorkTopic] {
        let res: HostContract.MemberWork = try await call(.memberWork)
        return res.topics
    }
}

/// One computer's `memberWork` as an invited person has it. A host without the read shows the empty state, not an error;
/// one that cannot be reached keeps the last topics.
@MainActor
@Observable
public final class MemberWorkStore {
    public enum Phase: Equatable, Sendable {
        case idle, loading, ready
        /// Could not reach the computer and nothing is loaded.
        case unreachable
    }

    public private(set) var topics: [HostContract.MemberWorkTopic] = []
    public private(set) var phase: Phase = .idle

    @ObservationIgnored private var inFlight: Task<Void, Never>?
    @ObservationIgnored private var again = false
    @ObservationIgnored private var refetch: Task<Void, Never>?
    @ObservationIgnored private let host: @MainActor () -> (any MemberWorkHost)?
    @ObservationIgnored private let debounce: Duration

    public init(host: @escaping @MainActor () -> (any MemberWorkHost)?, debounce: Duration = .seconds(2)) {
        self.host = host
        self.debounce = debounce
    }

    /// Reads the list: on appear and on pull to refresh. One read at a time; a call made while one is out asks for one
    /// more read after it, so the answer is never older than the call.
    public func load() async {
        if let inFlight {
            again = true
            await inFlight.value
            return
        }
        // Reset before the task starts: a call that lands before its first turn must still ask for one more read.
        again = false
        let task = Task { [weak self] in
            await self?.read()
            while self?.again == true {
                self?.again = false
                await self?.read()
            }
        }
        inFlight = task
        await task.value
        inFlight = nil
    }

    private func read() async {
        #if DEBUG
        if pinned { return }
        #endif
        guard let host = host() else {
            if topics.isEmpty { phase = .unreachable }
            return
        }
        if topics.isEmpty, phase == .idle { phase = .loading }
        do {
            topics = try await host.memberWork()
            phase = .ready
        } catch {
            if isUnknownMethod(error) {
                topics = []
                phase = .ready
            } else if topics.isEmpty {
                phase = .unreachable
            }
        }
    }

    /// A line arrived in a room she is in: the list may have moved. Re-read at most once per quiet spell.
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

    /// The host's database changed: what was read means nothing now.
    public func reset() {
        refetch?.cancel()
        topics = []
        phase = .idle
    }

    #if DEBUG
    /// A demo's answer stands: the demo computer has no host to read from.
    @ObservationIgnored private var pinned = false

    /// The demo's topics, as the host would have answered.
    public func seed(_ topics: [HostContract.MemberWorkTopic]) {
        self.topics = topics
        phase = .ready
        pinned = true
    }

    public func seedUnreachable() {
        topics = []
        phase = .unreachable
        pinned = true
    }
    #endif
}
