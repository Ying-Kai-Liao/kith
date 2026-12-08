import Foundation
import KithKit
import Observation

/// What the You glance cards and the section rows say, read from the owner's computer (or the sharers').
///
/// One instance lives per computer in `app` (`cached(for:)`), outside the You page, which is rebuilt each time it opens: coming
/// back shows the last answer at once and a reload only swaps in a newer one. A value is never blanked to refetch it.
@MainActor @Observable
public final class YouSummary {
    public var people: PeopleStore?
    public var spend: Double?
    public var spendFailed = false
    public var routines: (count: Int, agents: Int)?
    /// An invited person's own use this month, per agent, from every computer that shares agents with them.
    public var shared: [HostContract.MyUsageAgent]?
    public var sharedFailed = false

    /// Bumped by every load: an older answer that lands after a newer load started is dropped.
    private var generation = 0
    /// The computer's store `people` reads through: a replaced store (reconnect, re-pair) gets a new PeopleStore.
    private weak var peopleOwner: BotStore?

    public init() {}

    /// The summaries by computer. The app has one (`app`); a test makes its own, so tests that run side by side
    /// cannot wipe each other's entries.
    @MainActor
    public final class Cache {
        private var byKey: [String: YouSummary] = [:]
        public init() {}

        /// The summary for one computer (or `"shared"` for an invitee's sharers). A different key is a different
        /// instance, so one computer's numbers never show under another.
        public func summary(for key: String) -> YouSummary {
            if let existing = byKey[key] { return existing }
            let fresh = YouSummary()
            byKey[key] = fresh
            return fresh
        }

        /// Drops every summary: a different account must start empty.
        public func forgetAll() { byKey = [:] }
    }

    /// The app's cache. Only an account switch or sign-out clears it (`AppStore.switchAccount`, `startOver`).
    public static let app = Cache()

    public static func cached(for key: String) -> YouSummary { app.summary(for: key) }
    public static func forgetAll() { app.forgetAll() }

    public var routinesLine: String {
        guard let routines else { return "Scheduled work for your agents" }
        if routines.count == 0 { return "None yet" }
        return "\(routines.count) on \(routines.agents) agent\(routines.agents == 1 ? "" : "s")"
    }

    public func loadOwned(store: BotStore) async {
        if peopleOwner !== store {
            people = PeopleStore(store: store)
            peopleOwner = store
        }
        let people = self.people ?? PeopleStore(store: store)
        var routines: (@MainActor () async throws -> (count: Int, agents: Int))?
        var spend: (@MainActor () async throws -> Double)?
        if let client = store.client {
            routines = {
                let listing = try await client.kithSchedules(refresh: false)
                let plain = KithFollowUps.plain(listing.schedules)
                return (plain.count, Set(plain.map { $0.botId ?? $0.agent ?? $0.id }).count)
            }
            spend = { try await client.usageReport(.month).total }
        }
        await load(people: people, plugins: { await store.refreshPlugins() }, routines: routines, spend: spend)
    }

    /// The host calls run side by side. A nil `routines` / `spend` is a computer that is offline. A call that fails
    /// keeps the value already shown; only the first read of a value may say it failed.
    func load(
        people: PeopleStore,
        plugins: @escaping @MainActor () async -> Void,
        routines: (@MainActor () async throws -> (count: Int, agents: Int))?,
        spend: (@MainActor () async throws -> Double)?
    ) async {
        generation += 1
        let mine = generation
        if self.people == nil { self.people = people }
        async let loadedPeople: Void = people.load()
        async let loadedPlugins: Void = plugins()
        async let loadedRoutines = Self.attempt(routines)
        async let loadedSpend = Self.attempt(spend)
        let (r, s) = await (loadedRoutines, loadedSpend)
        await loadedPeople
        await loadedPlugins
        guard mine == generation, !Task.isCancelled else { return }
        if case .success(let value) = r { self.routines = value }
        switch s {
        case .success(let value):
            self.spend = value
            spendFailed = false
        case .failure:
            if self.spend == nil { spendFailed = true }
        }
    }

    private static func attempt<T>(_ call: (@MainActor () async throws -> T)?) async -> Result<T, Error> {
        guard let call else { return .failure(CancellationError()) }
        do { return .success(try await call()) } catch { return .failure(error) }
    }

    public func loadShared(stores: [BotStore]) async {
        var reads: [(@MainActor () async throws -> [HostContract.MyUsageAgent])?] = []
        for store in stores {
            if let client = store.client {
                reads.append { try await client.myUsage().agents }
            } else {
                reads.append(nil)
            }
        }
        await loadShared(reads: reads)
    }

    /// One read per sharer's computer (nil: it is offline), all at once.
    func loadShared(reads: [(@MainActor () async throws -> [HostContract.MyUsageAgent])?]) async {
        generation += 1
        let mine = generation
        // All reads start now; each is awaited in turn.
        let tasks = reads.map { read in Task { await Self.attempt(read) } }
        var results: [Result<[HostContract.MyUsageAgent], Error>] = []
        for task in tasks { results.append(await task.value) }
        guard mine == generation, !Task.isCancelled else { return }
        var all: [HostContract.MyUsageAgent] = []
        var failed = false
        for result in results {
            switch result {
            case .success(let agents): all += agents
            case .failure: failed = true
            }
        }
        // A sharer's Mac that did not answer leaves a sum that is not theirs to show: on the first read none of it is;
        // later the last whole answer stays.
        if failed, shared != nil { return }
        sharedFailed = failed
        shared = failed ? nil : all
    }

    #if DEBUG
    public func demo() async {
        let demoPeople = PeopleStore.demo()
        people = demoPeople
        await demoPeople.load()
        spend = 42
        routines = (12, 5)
        shared = [.init(agent: "designer", name: "Designer", spentCents: 400, limitCents: 1000), .init(agent: "coder", name: "Coder", spentCents: 200, limitCents: 1000)]
    }
    #endif
}
