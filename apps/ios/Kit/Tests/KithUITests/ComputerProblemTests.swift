import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func mac(_ name: String, keyByte: UInt8) -> Computer {
    let key = Data(repeating: keyByte, count: 32)
    let encoded = key.base64EncodedString().replacingOccurrences(of: "+", with: "-")
        .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    return Computer(id: RelayCrypto.computerId(signKey: key), name: name, signKey: encoded)
}

private final class Tokens: InviteTokenStore, @unchecked Sendable {
    var invites: [ComputerID: StoredInvite] = [:]
    func stored(for computer: ComputerID) -> StoredInvite? { invites[computer] }
    func keep(_ invite: StoredInvite, for computer: ComputerID) throws { invites[computer] = invite }
    func forget(_ computer: ComputerID) { invites[computer] = nil }
}

/// An account with the given computers, each in the connection asked for.
@MainActor private func account(_ computers: [(Computer, BotStore.Connection)], members: Set<ComputerID> = [],
                                suite: String) -> AccountStore {
    let storage = SharedStore.Context(accountID: "problem-user", suite: suite)
    storage.computers = computers.map(\.0)
    let tokens = Tokens()
    for id in members { tokens.invites[id] = StoredInvite(inviteId: "inv", token: String(repeating: "a", count: 43)) }
    let accounts = AccountStore(storage: storage, cloud: nil, inviteTokens: tokens) { computer in
        BotStore(computer: computer, storage: storage) { FakeRemote(.connecting) }
    }
    accounts.setActive(false)
    for (computer, connection) in computers { accounts.store(for: computer.id)?.connection = connection }
    return accounts
}

private func withSuite<T>(_ body: (String) throws -> T) rethrows -> T {
    let suite = "ComputerProblemTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    return try body(suite)
}

@MainActor @Test func offlineUnreachableAndUnauthorizedShowACard() {
    withSuite { suite in
        let a = mac("A", keyByte: 1), b = mac("B", keyByte: 2), c = mac("C", keyByte: 3)
        let seen = Date(timeIntervalSince1970: 1_000)
        let accounts = account([(a, .computerOffline(lastSeen: seen)), (b, .offline("no route")), (c, .unauthorized("Access was removed."))],
                               suite: suite)
        defer { accounts.retire() }
        let problems = ComputerProblem.all(in: accounts, hidden: "")
        #expect(problems.map(\.id) == [a.id, b.id, c.id])
        #expect(problems[0].kind == .offline(lastSeen: seen))
        #expect(problems[1].kind == .unreachable)
        #expect(problems[2].kind == .unauthorized(message: "Access was removed."))
        #expect(problems.allSatisfy { $0.hasPage })
    }
}

@MainActor @Test func connectingOnlineAndUnpairedShowNoCard() {
    withSuite { suite in
        let accounts = account([(mac("A", keyByte: 1), .connecting), (mac("B", keyByte: 2), .online), (mac("C", keyByte: 3), .unpaired)],
                               suite: suite)
        defer { accounts.retire() }
        #expect(ComputerProblem.all(in: accounts, hidden: "").isEmpty)
    }
}

@MainActor @Test func aVersionMismatchNeverShowsAProblemCard() {
    withSuite { suite in
        let a = mac("A", keyByte: 1)
        let accounts = account([(a, .computerOffline(lastSeen: nil))], suite: suite)
        defer { accounts.retire() }
        #expect(ComputerProblem.all(in: accounts, hidden: "").count == 1)
        // A host from before protocol levels, older than this app needs: the update card's case.
        accounts.store(for: a.id)?.hostVersion = HostVersion(version: "2.11.1")
        #expect(accounts.store(for: a.id)?.mismatch != nil)
        #expect(ComputerProblem.all(in: accounts, hidden: "").isEmpty)
    }
}

@MainActor @Test func aComputerHiddenFromCrewShowsNoCard() {
    withSuite { suite in
        let a = mac("A", keyByte: 1), b = mac("B", keyByte: 2)
        let accounts = account([(a, .offline("x")), (b, .offline("y"))], suite: suite)
        defer { accounts.retire() }
        let problems = ComputerProblem.all(in: accounts, hidden: a.id)
        #expect(problems.map(\.id) == [b.id])
        #expect(ComputerProblem.healthLine(in: accounts, hidden: a.id) == "1 Mac · 1 offline")
    }
}

@MainActor @Test func anOlderCopyOfAnOfflineMacShowsNoCardButAnUnauthorizedOneDoes() {
    withSuite { suite in
        let old = mac("Studio", keyByte: 1), current = mac("Studio", keyByte: 2), turnedAway = mac("Mini", keyByte: 3)
        let accounts = account([(old, .offline("x")), (current, .online), (turnedAway, .unauthorized("Revoked"))], suite: suite)
        defer { accounts.retire() }
        #expect(accounts.isStale(old.id))
        #expect(ComputerProblem.all(in: accounts, hidden: "").map(\.id) == [turnedAway.id])
    }
}

@MainActor @Test func aMemberComputerGetsACardWithoutAPage() {
    withSuite { suite in
        let a = mac("A", keyByte: 1), joined = mac("Mia's", keyByte: 2)
        let accounts = account([(a, .online), (joined, .offline("x"))], members: [joined.id], suite: suite)
        defer { accounts.retire() }
        let problems = ComputerProblem.all(in: accounts, hidden: "")
        #expect(problems.map(\.id) == [joined.id])
        #expect(problems.first?.hasPage == false)
    }
}

@MainActor @Test func healthLineCountsShownMacs() {
    withSuite { suite in
        let a = mac("A", keyByte: 1), b = mac("B", keyByte: 2), c = mac("C", keyByte: 3)
        let empty = account([], suite: suite)
        defer { empty.retire() }
        #expect(ComputerProblem.healthLine(in: empty, hidden: "") == "No Macs yet")
        let healthy = account([(a, .online), (b, .connecting)], suite: suite)
        defer { healthy.retire() }
        #expect(ComputerProblem.healthLine(in: healthy, hidden: "") == "2 Macs · all running")
        let offline = account([(a, .online), (b, .offline("x")), (c, .computerOffline(lastSeen: nil))], suite: suite)
        defer { offline.retire() }
        #expect(ComputerProblem.healthLine(in: offline, hidden: "") == "3 Macs · 2 offline")
        let mixed = account([(a, .online), (b, .offline("x")), (c, .unauthorized("no"))], suite: suite)
        defer { mixed.retire() }
        #expect(ComputerProblem.healthLine(in: mixed, hidden: "") == "3 Macs · 2 need a look")
    }
}

private func health(state: HostContract.HostState?, holding: Bool = false, blocked: HostContract.HostGateBlock? = nil, waiting: Int64 = 3,
                    processes: Int64? = 62, freeGB: Int64 = 4, kith: [String] = ["machine", "agents"]) -> HostContract.HostHealth {
    HostContract.HostHealth(
        at: 0, memory: HostContract.HostMemory(pressure: .normal),
        disks: [HostContract.HostDisk(mount: "/System/Volumes/Data", name: "Data", totalBytes: 500_000_000_000,
                                      freeBytes: freeGB * 1_000_000_000, kith: kith)],
        gate: HostContract.HostGate(running: 3, waiting: waiting, blocked: blocked, maxRunning: 4),
        claudeProcesses: processes, state: state, holding: holding)
}

@MainActor private func problems(_ h: HostContract.HostHealth?, connection: BotStore.Connection = .online, suite: String,
                                 members: Set<ComputerID> = []) -> [ComputerProblem.Kind] {
    let a = mac("A", keyByte: 1)
    let accounts = account([(a, connection)], members: members, suite: suite)
    defer { accounts.retire() }
    accounts.store(for: a.id)?.machineHealth = h
    return ComputerProblem.all(in: accounts, hidden: "").map(\.kind)
}

@MainActor @Test func heldRunsAndLowSpaceBecomeProblems() {
    withSuite { suite in
        #expect(problems(health(state: .busy, holding: true, blocked: .slots), suite: suite) == [.overloaded(processes: 62, waiting: 3)])
        #expect(problems(health(state: .busy, holding: true, blocked: .memory, freeGB: 200), suite: suite) == [.shortOnMemory(waiting: 3)])
        #expect(problems(health(state: .lowDisk), suite: suite) == [.lowSpace(disk: "Macintosh HD", freeBytes: 4_000_000_000, holdsAgents: true)])
    }
}

@MainActor @Test func anOrdinaryQueueBusyAlonePlainOkAndOlderHostsRaiseNothing() {
    withSuite { suite in
        // Slots held while not busy is an ordinary queue.
        #expect(problems(health(state: .ok, holding: true, blocked: .slots, freeGB: 200), suite: suite).isEmpty)
        #expect(problems(health(state: .busy, freeGB: 200), suite: suite).isEmpty)
        #expect(problems(health(state: .ok, freeGB: 200), suite: suite).isEmpty)
        #expect(problems(health(state: nil), suite: suite).isEmpty)
        #expect(problems(nil, suite: suite).isEmpty)
    }
}

@MainActor @Test func theConnectionWinsOverHealthAndAMemberHasNone() {
    withSuite { suite in
        let held = health(state: .busy, holding: true, blocked: .slots)
        #expect(problems(held, connection: .offline("x"), suite: suite) == [.unreachable])
        #expect(problems(held, connection: .unauthorized("no"), suite: suite) == [.unauthorized(message: "no")])
        #expect(problems(held, suite: suite, members: [mac("A", keyByte: 1).id]).isEmpty)
    }
}

@MainActor @Test func bothHealthProblemsShowOnThePageAndTheHigherOnTheCard() {
    withSuite { suite in
        let a = mac("A", keyByte: 1)
        let accounts = account([(a, .online)], suite: suite)
        defer { accounts.retire() }
        guard let store = accounts.store(for: a.id) else { return }
        store.machineHealth = health(state: .lowDisk, holding: true, blocked: .memory)
        let page = ComputerProblem.list(store: store, isStale: false, hasPage: true).map(\.kind)
        #expect(page.count == 2)
        #expect(page.first == .shortOnMemory(waiting: 3))
        #expect(ComputerProblem.all(in: accounts, hidden: "").map(\.kind) == [page[0]])
        // Stale health raises nothing.
        #expect(ComputerProblem.list(store: store, isStale: true, hasPage: true).isEmpty)
    }
}

@MainActor @Test func healthLineNamesTheKindOrSaysNeedALook() {
    withSuite { suite in
        let a = mac("A", keyByte: 1), b = mac("B", keyByte: 2), c = mac("C", keyByte: 3)
        let busy = account([(a, .online), (b, .online), (c, .online)], suite: suite)
        defer { busy.retire() }
        busy.store(for: a.id)?.machineHealth = health(state: .busy, holding: true, blocked: .slots)
        #expect(ComputerProblem.healthLine(in: busy, hidden: "") == "3 Macs · 1 busy")
        busy.store(for: b.id)?.machineHealth = health(state: .lowDisk)
        #expect(ComputerProblem.healthLine(in: busy, hidden: "") == "3 Macs · 2 need a look")
        busy.store(for: a.id)?.machineHealth = health(state: .lowDisk)
        #expect(ComputerProblem.healthLine(in: busy, hidden: "") == "3 Macs · 2 low on space")
    }
}
