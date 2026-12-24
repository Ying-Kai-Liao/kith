import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private let unknownMethod = HostError.http(404, "unknown method")

private func row(_ on: Bool, kept: Int64? = 0, agent: String = "designer", person: String = "ben") -> HostContract.GuestRoutine {
    .init(agent: agent, person: person, on: on, kept: kept)
}

/// A host double for the routines switch: rows and errors are set per test, and every call is recorded.
private actor FakeHost: GuestRoutinesHost {
    var rows: [HostContract.GuestRoutine]
    var readError: Error?
    var setError: Error?
    /// A change that reaches the host although its reply is lost.
    var applyBeforeError = false
    var reads = 0
    var sets: [String] = []
    var duringRead: (@Sendable () async -> Void)?
    var duringSet: (@Sendable () async -> Void)?

    init(_ rows: [HostContract.GuestRoutine] = []) { self.rows = rows }
    func failRead(_ error: Error?) { readError = error }
    func failSet(_ error: Error?, applied: Bool = false) { setError = error; applyBeforeError = applied }
    func setRows(_ value: [HostContract.GuestRoutine]) { rows = value }
    func whileReading(_ run: (@Sendable () async -> Void)?) { duringRead = run }
    func whileSetting(_ run: (@Sendable () async -> Void)?) { duringSet = run }

    func guestRoutines(agent: String?, person: String?) async throws -> HostContract.GuestRoutines {
        reads += 1
        let said = rows.filter { (agent == nil || $0.agent == agent) && (person == nil || $0.person == person) }
        await duringRead?()
        if let readError { throw readError }
        return .init(shares: said)
    }

    func setGuestRoutines(agent: String, person: String, on: Bool) async throws -> HostContract.GuestRoutine {
        sets.append("\(agent)/\(person)/\(on)")
        await duringSet?()
        let kept = rows.first { $0.agent == agent && $0.person == person }?.kept ?? 0
        let said = HostContract.GuestRoutine(agent: agent, person: person, on: on, kept: kept)
        if setError == nil || applyBeforeError {
            rows.removeAll { $0.agent == agent && $0.person == person }
            rows.append(said)
        }
        if let setError { throw setError }
        return said
    }
}

@MainActor
@Suite struct GuestRoutinesModelTests {
    private func loaded(_ host: FakeHost) async -> GuestRoutinesModel {
        let model = GuestRoutinesModel(host: host)
        await model.load(agent: "designer")
        return model
    }

    private func set(_ on: Bool, _ model: GuestRoutinesModel) async -> Bool {
        await model.set(on, agent: "designer", person: "ben", name: "Ben", computer: "Studio Mac")
    }

    private func isOn(_ model: GuestRoutinesModel) -> Bool? { model.row(agent: "designer", person: "ben")?.on }
    private func error(_ model: GuestRoutinesModel) -> String? { model.error(agent: "designer", person: "ben") }

    @Test func nothingIsKnownUntilTheHostAnswers() async {
        let host = FakeHost([row(true)])
        let model = GuestRoutinesModel(host: host)
        #expect(!model.answered)
        #expect(isOn(model) == nil)
        await model.load(agent: "designer")
        #expect(model.answered)
        #expect(isOn(model) == true)
    }

    @Test func aHostWithoutTheMethodShowsNothing() async {
        let model = GuestRoutinesModel(host: NoGuestRoutinesHost())
        await model.load(agent: "designer")
        #expect(model.unsupported)
        #expect(!model.answered)
        #expect(error(model) == nil)
    }

    @Test func anotherReadFailureShowsNothingAndSaysNothing() async {
        let host = FakeHost([row(true)])
        await host.failRead(HostError.http(500, "No."))
        let model = await loaded(host)
        #expect(!model.answered)
        #expect(!model.unsupported)
        #expect(isOn(model) == nil)
        #expect(error(model) == nil)
    }

    @Test func aLaterFailedReadKeepsWhatTheHostLastSaid() async {
        let host = FakeHost([row(true)])
        let model = await loaded(host)
        await host.failRead(HostError.unreachable)
        await model.load(agent: "designer")
        #expect(model.answered)
        #expect(isOn(model) == true)
    }

    @Test func theSwitchFollowsTheHostAnswer() async {
        let host = FakeHost([row(false)])
        let model = await loaded(host)
        #expect(await set(true, model))
        #expect(await host.sets == ["designer/ben/true"])
        #expect(isOn(model) == true)
        #expect(!model.busy)
    }

    @Test func twoFastTapsSendOneChange() async {
        let host = FakeHost([row(false)])
        let model = await loaded(host)
        await host.whileSetting {
            await MainActor.run { #expect(model.busy) }
            // What the host last said, not what was tapped.
            await MainActor.run { #expect(model.row(agent: "designer", person: "ben")?.on == false) }
            let second = await model.set(true, agent: "designer", person: "ben", name: "Ben", computer: "Studio Mac")
            #expect(!second)
        }
        #expect(await set(true, model))
        #expect(await host.sets == ["designer/ben/true"])
    }

    @Test func aReadThatStartedBeforeAChangeDoesNotUndoIt() async {
        let host = FakeHost([row(false)])
        let model = await loaded(host)
        await host.whileReading {
            await host.whileReading(nil)
            _ = await model.set(true, agent: "designer", person: "ben", name: "Ben", computer: "Studio Mac")
        }
        await model.load(agent: "designer")
        #expect(isOn(model) == true)
    }

    @Test func aRefusalShowsTheHostsReason() async {
        let host = FakeHost([row(false)])
        let model = await loaded(host)
        await host.failSet(HostError.http(400, "Ben left."))
        #expect(!(await set(true, model)))
        #expect(error(model) == "Ben left.")
        #expect(model.error(agent: "designer", person: "ada") == nil)
        #expect(isOn(model) == false)
        #expect(await host.reads == 1)
    }

    @Test func noReplyReadsAgainAndSaysWhichWayFailed() async {
        for (on, words) in [(true, "Couldn't turn this on. Try again."),
                            (false, "Couldn't turn this off. Ben's routines are still on. Try again.")] {
            let host = FakeHost([row(!on)])
            let model = await loaded(host)
            await host.failSet(HostError.unreachable)
            #expect(!(await set(on, model)))
            #expect(await host.reads == 2)
            #expect(error(model) == words)
            #expect(isOn(model) == !on)
        }
    }

    @Test func aLostReplyToAChangeThatTookIsNotAFailure() async {
        let host = FakeHost([row(false)])
        let model = await loaded(host)
        await host.failSet(URLError(.timedOut), applied: true)
        #expect(await set(true, model))
        #expect(isOn(model) == true)
        #expect(error(model) == nil)
    }

    @Test func noReplyAndNoReadSaysItMayNotHaveChanged() async {
        let host = FakeHost([row(false)])
        let model = await loaded(host)
        await host.failSet(HostError.unreachable)
        await host.failRead(HostError.unreachable)
        #expect(!(await set(true, model)))
        #expect(error(model) == "Couldn't reach Studio Mac. This may not have changed.")
    }

    @Test func aChangeThatWorksClearsTheError() async {
        let host = FakeHost([row(false)])
        let model = await loaded(host)
        await host.failSet(HostError.http(400, "No."))
        _ = await set(true, model)
        await host.failSet(nil)
        #expect(await set(true, model))
        #expect(error(model) == nil)
    }

    @Test func theStoppedLineCountsWhatIsKeptWhileOff() async {
        for (given, words) in [
            (row(false, kept: 1), "Ben's routine is stopped. It goes on when you turn this on."),
            (row(false, kept: 2), "Ben's 2 routines are stopped. They go on when you turn this on."),
            (row(false, kept: 0), nil),
            (row(false, kept: nil), nil),
            (row(true, kept: 2), nil),
        ] as [(HostContract.GuestRoutine, String?)] {
            let model = await loaded(FakeHost([given]))
            #expect(model.stoppedLine(agent: "designer", person: "ben", name: "Ben") == words)
        }
    }

    private func question(_ host: FakeHost) async -> GuestRoutinesModel.StopQuestion? {
        await GuestRoutinesModel(host: host).stopQuestion(agent: "designer", person: "ben")
    }

    @Test func stopSharingAsksWheneverRoutinesMayEnd() async {
        #expect(await question(FakeHost([row(true, kept: 2)])) == .kept(2))
        #expect(await question(FakeHost([row(false, kept: 1)])) == .kept(1))
        #expect(await question(FakeHost([row(true, kept: 0)])) == nil)
        #expect(await question(FakeHost([])) == nil)
        #expect(await question(FakeHost([row(true, kept: nil)])) == .unknown)
        let failing = FakeHost([row(true, kept: 0)])
        await failing.failRead(HostError.unreachable)
        #expect(await question(failing) == .unknown)
        let old = FakeHost()
        await old.failRead(unknownMethod)
        #expect(await question(old) == nil)
    }

    @Test func stopSharingReadsAgain() async {
        let host = FakeHost([row(false, kept: 0)])
        let model = await loaded(host)
        await host.setRows([row(true, kept: 3)])
        #expect(await model.stopQuestion(agent: "designer", person: "ben") == .kept(3))
    }

    @Test func afterAShareBothSwitchesAreTriedAndTheWordsNameWhatFailed() async {
        for (routines, accounts, words) in [
            (true, true, nil),
            (false, true, "Shared designer with Ben, but routines didn't turn on. Turn the switch on to try again."),
            (true, false, "Shared designer with Ben, but Ben's accounts didn't turn on. Turn the switch on to try again."),
            (false, false, "Shared designer with Ben, but routines and Ben's accounts didn't turn on. Turn the switches on to try again."),
        ] as [(Bool, Bool, String?)] {
            var tried: [String] = []
            let said = await GuestRoutineWords.afterShare(agent: "designer", person: "Ben",
                                                          routines: { tried.append("routines"); return routines },
                                                          accounts: { tried.append("accounts"); return accounts })
            #expect(said == words)
            #expect(tried == ["routines", "accounts"])
        }
        // A switch that wasn't asked for is neither tried nor named.
        #expect(await GuestRoutineWords.afterShare(agent: "designer", person: "Ben", routines: nil, accounts: nil) == nil)
    }
}

@Suite struct GuestRoutineWordsTests {
    @Test func theSpecCopy() {
        #expect(GuestRoutineWords.title("Ben") == "Routines for Ben")
        #expect(GuestRoutineWords.title("James") == "Routines for James")
        #expect(GuestRoutineWords.line == "Checks and reminders count toward your usage")
        #expect(GuestRoutineWords.stopTitle(person: "Ben", agent: "designer") == "Stop sharing designer with Ben?")
        #expect(GuestRoutineWords.stopMessage(.kept(1), person: "Ben", agent: "designer")
                == "Ben's routine with designer ends for good. Sharing again doesn't bring it back.")
        #expect(GuestRoutineWords.stopMessage(.kept(2), person: "Ben", agent: "designer")
                == "Ben's 2 routines with designer end for good. Sharing again doesn't bring them back.")
        #expect(GuestRoutineWords.stopMessage(.unknown, person: "Ben", agent: "designer")
                == "Any routines Ben has with designer end for good. Sharing again doesn't bring them back.")
    }
}
