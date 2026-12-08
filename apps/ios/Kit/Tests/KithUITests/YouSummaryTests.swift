import Foundation
import KithKit
import Testing
@testable import KithUI

/// A host whose people read waits until the test lets it through, and counts the calls.
private final class SlowPeopleHost: PeopleHost, @unchecked Sendable {
    var name: String
    var calls = 0
    var gate: CheckedContinuation<Void, Never>?
    var hold = false
    init(_ name: String) { self.name = name }

    func people() async throws -> [HostPerson] {
        calls += 1
        if hold { await withCheckedContinuation { gate = $0 } }
        return [HostPerson(personId: name, name: name, agents: [:])]
    }
    func invites() async throws -> [HostInvite] { [] }
    func createInvite(name: String?, personId: String?, agents: [String: InviteRole]) async throws -> CreatedInvite { throw CancellationError() }
    func revokeInvite(_ inviteId: String) async throws {}
    func setPersonAccess(personId: String, agents: [String: InviteRole]?, projects: [String]?) async throws {}
    func revokePerson(_ personId: String) async throws {}
    func unrevokePerson(_ personId: String) async throws {}
    func audit(since: Date?, personId: String?) async throws -> [AuditRow] { [] }
    func projectList() async throws -> [HQProject] { [] }
}

private struct Boom: Error {}

@MainActor private func run(_ summary: YouSummary, people: PeopleStore, spend: Double?) async {
    await summary.load(people: people, plugins: {}, routines: { (1, 1) }, spend: {
        guard let spend else { throw Boom() }
        return spend
    })
}

@MainActor @Test func aSecondLoadKeepsTheOldValuesWhilePending() async {
    let host = SlowPeopleHost("sam")
    let people = PeopleStore { host }
    let summary = YouSummary()
    await run(summary, people: people, spend: 10)
    #expect(summary.spend == 10 && summary.people?.people.map(\.personId) == ["sam"])

    host.hold = true
    let second = Task { await run(summary, people: people, spend: 20) }
    while host.calls < 2 { await Task.yield() }
    // The fetch is still pending: nothing blanked.
    #expect(summary.spend == 10)
    #expect(summary.routines?.count == 1)
    #expect(summary.people === people)
    #expect(summary.people?.people.map(\.personId) == ["sam"])
    host.gate?.resume()
    await second.value
    #expect(summary.spend == 20)
}

@MainActor @Test func aFailedReloadKeepsTheLastGoodValue() async {
    let host = SlowPeopleHost("sam")
    let people = PeopleStore { host }
    let summary = YouSummary()
    await run(summary, people: people, spend: 10)
    await run(summary, people: people, spend: nil)
    #expect(summary.spend == 10 && !summary.spendFailed)
    let first = YouSummary()
    await run(first, people: people, spend: nil)
    #expect(first.spend == nil && first.spendFailed)
}

@MainActor @Test func reopeningGetsTheCachedSummaryAndAnotherComputerGetsItsOwn() async {
    let host = SlowPeopleHost("sam")
    let cache = YouSummary.Cache()
    let a = cache.summary(for: "a")
    await run(a, people: PeopleStore { host }, spend: 7)
    let again = cache.summary(for: "a")
    #expect(again === a && again.spend == 7)
    let other = cache.summary(for: "b")
    #expect(other !== a && other.spend == nil && other.people == nil && other.routines == nil)
}

@MainActor @Test func sharedKeepsTheLastWholeAnswerWhenASharerFailsLater() async {
    let summary = YouSummary()
    let agent = HostContract.MyUsageAgent(agent: "coder", name: "Coder", spentCents: 5, limitCents: nil)
    await summary.loadShared(reads: [{ [agent] }, { [agent] }])
    #expect(summary.shared?.count == 2)
    await summary.loadShared(reads: [{ [agent] }, { throw Boom() }])
    #expect(summary.shared?.count == 2 && !summary.sharedFailed)
    let first = YouSummary()
    await first.loadShared(reads: [{ [agent] }, { throw Boom() }])
    #expect(first.shared == nil && first.sharedFailed)
}

@MainActor @Test func forgettingAllStartsEveryComputerEmpty() async {
    let host = SlowPeopleHost("sam")
    let cache = YouSummary.Cache()
    let a = cache.summary(for: "forget")
    await run(a, people: PeopleStore { host }, spend: 7)
    cache.forgetAll()
    let again = cache.summary(for: "forget")
    #expect(again !== a && again.spend == nil && again.people == nil)
}
