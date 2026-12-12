import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private struct Refused: Error {}

/// The cloud and the account, scripted; records what was asked and in what order.
@MainActor
private final class FakeLeave: MemberLeaveDeps {
    var results: [ComputerID: Error] = [:]
    private(set) var calls: [(computer: ComputerID, membership: String)] = []
    private(set) var forgotten: [ComputerID] = []
    private(set) var refreshed = 0

    func leave(_ computer: ComputerID, membershipId: String) async throws {
        calls.append((computer, membershipId))
        if let error = results[computer] { throw error }
    }

    func forget(_ computer: ComputerID) { forgotten.append(computer) }
    func refresh() async { refreshed += 1 }
}

private func cloud(_ id: String, _ name: String, role: ComputerRole, membership: String?) -> CloudComputer {
    CloudComputer(computerId: id, name: name, signKey: "k", role: role, membershipId: membership)
}

@MainActor
@Suite struct MemberLeaveTests {
    @Test func namesTheMembershipAndForgetsTheComputer() async {
        let deps = FakeLeave()
        let targets = MemberLeave.targets(ids: ["a"], cloud: [cloud("a", "Studio Mac", role: .member, membership: "mem_a")], reported: ["a": true])
        let outcome = await MemberLeave.leave(targets, owner: "Kai", deps: deps)
        #expect(outcome == .left)
        #expect(deps.calls.map(\.membership) == ["mem_a"])
        #expect(deps.forgotten == ["a"])
        #expect(deps.refreshed == 1)
    }

    @Test func aRetryNamesTheSameMembership() async {
        let deps = FakeLeave()
        deps.results["a"] = URLError(.notConnectedToInternet)
        let targets = MemberLeave.targets(ids: ["a"], cloud: [cloud("a", "Studio Mac", role: .member, membership: "mem_a")], reported: ["a": true])
        #expect(await MemberLeave.leave(targets, owner: "Kai", deps: deps) == .failed(MemberLeaveWords.noConnection(owner: "Kai")))
        #expect(deps.forgotten.isEmpty)
        deps.results["a"] = nil
        #expect(await MemberLeave.leave(targets, owner: "Kai", deps: deps) == .left)
        #expect(deps.calls.map(\.membership) == ["mem_a", "mem_a"])
    }

    @Test func onlyMemberComputersAreLeft() async {
        let deps = FakeLeave()
        let list = [cloud("a", "Studio Mac", role: .member, membership: "mem_a"), cloud("own", "My Mac", role: .owner, membership: nil)]
        let targets = MemberLeave.targets(ids: ["a", "own", "unknown"], cloud: list, reported: ["a": true, "own": true])
        #expect(targets.map(\.computerId) == ["a"])
        _ = await MemberLeave.leave(targets, owner: "Kai", deps: deps)
        #expect(deps.calls.map(\.computer) == ["a"])
    }

    @Test func aRefusalSaysNothingChanged() async {
        let deps = FakeLeave()
        deps.results["a"] = CloudError(status: 404, code: "notFound")
        let targets = MemberLeave.targets(ids: ["a"], cloud: [cloud("a", "Studio Mac", role: .member, membership: "mem_a")], reported: ["a": true])
        #expect(await MemberLeave.leave(targets, owner: "Kai", deps: deps) == .failed(MemberLeaveWords.refused(owner: "Kai")))
        #expect(deps.refreshed == 0)
    }

    @Test func noMembershipIdIsRefusedWithoutACall() async {
        let deps = FakeLeave()
        let targets = MemberLeave.targets(ids: ["a"], cloud: [cloud("a", "Studio Mac", role: .member, membership: nil)], reported: ["a": true])
        #expect(await MemberLeave.leave(targets, owner: "Kai", deps: deps) == .failed(MemberLeaveWords.refused(owner: "Kai")))
        #expect(deps.calls.isEmpty)
    }

    @Test func partialFailureNamesBothComputers() async {
        let deps = FakeLeave()
        deps.results["b"] = URLError(.timedOut)
        let list = [cloud("a", "Studio Mac", role: .member, membership: "mem_a"), cloud("b", "Kai's MacBook", role: .member, membership: "mem_b")]
        let targets = MemberLeave.targets(ids: ["a", "b"], cloud: list, reported: ["a": true, "b": true])
        let outcome = await MemberLeave.leave(targets, owner: "Kai", deps: deps)
        #expect(outcome == .failed(.init(title: "Left on Studio Mac", detail: "Kai's MacBook didn't answer.")))
        #expect(deps.forgotten == ["a"])
        #expect(deps.refreshed == 1)
    }

    @Test func aMacThatNeverReportedIsNotLeftAndIsNamed() async {
        let deps = FakeLeave()
        let list = [cloud("a", "Studio Mac", role: .member, membership: "mem_a"), cloud("b", "Kai's MacBook", role: .member, membership: "mem_b")]
        let targets = MemberLeave.targets(ids: ["a", "b"], cloud: list, reported: ["a": true, "b": false])
        let outcome = await MemberLeave.leave(targets, owner: "Kai", deps: deps)
        #expect(deps.calls.map(\.computer) == ["a"])
        #expect(outcome == .failed(.init(title: "Left on Studio Mac", detail: "Kai's MacBook needs a Kith update before you can leave it.", canRetry: false)))
    }

    @Test func everyTargetSkippedKeepsTheRefusedLine() async {
        let deps = FakeLeave()
        let targets = MemberLeave.targets(ids: ["b"], cloud: [cloud("b", "Kai's MacBook", role: .member, membership: "mem_b")], reported: [:])
        #expect(await MemberLeave.leave(targets, owner: "Kai", deps: deps) == .failed(MemberLeaveWords.refused(owner: "Kai")))
        #expect(deps.calls.isEmpty)
    }

    @Test func theFailureWordsFollowTheDesign() {
        #expect(MemberLeaveWords.noConnection(owner: "Kai") == .init(title: "Couldn't leave Kai's agents", detail: "No connection. Nothing changed."))
        #expect(MemberLeaveWords.refused(owner: "Kai") == .init(title: "Couldn't leave Kai's agents", detail: "Nothing changed."))
        #expect(MemberLeaveWords.partial(left: ["A"], failed: [], skipped: ["B", "C"])
            == .init(title: "Left on A", detail: "B and C need a Kith update before you can leave them.", canRetry: false))
        // Both kinds left: the didn't-answer form, with the button.
        #expect(MemberLeaveWords.partial(left: ["A"], failed: ["B"], skipped: ["C"]) == .init(title: "Left on A", detail: "B didn't answer."))
    }

    @Test func theGateNeedsAReportedMemberLeave() {
        let list = [cloud("a", "Studio Mac", role: .member, membership: "mem_a"), cloud("b", "Kai's MacBook", role: .member, membership: "mem_b")]
        #expect(!MemberLeave.canLeave(MemberLeave.targets(ids: ["a"], cloud: list, reported: [:])))
        #expect(!MemberLeave.canLeave(MemberLeave.targets(ids: ["a"], cloud: list, reported: ["a": false])))
        #expect(MemberLeave.canLeave(MemberLeave.targets(ids: ["a", "b"], cloud: list, reported: ["a": false, "b": true])))
    }

    @Test func theConfirmNamesTheSignInsItDeletes() {
        #expect(MemberLeaveWords.message(owner: "Kai", services: [])
            == "Kai's agents and rooms stop working for you on all your devices. Kai sees that you left, and has to share again for you to come back.")
        #expect(MemberLeaveWords.message(owner: "Kai", services: ["Google Drive", "Notion"])
            == "Kai's agents and rooms stop working for you on all your devices, and your Google Drive and Notion sign-in is deleted. Kai sees that you left, and has to share again for you to come back.")
        #expect(MemberLeaveWords.toast(owner: "Kai") == "You left Kai's agents. Your chat with Kai stays.")
    }
}
