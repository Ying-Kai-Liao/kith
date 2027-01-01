import Foundation
import Testing
@testable import KithKit

// Group routines and roles on the phone: the host's frozen answers (serve/contract/host/fixtures/roomRo*.json) read into
// the words of Room info, the routine page and You > Routines.

private let fixtureDir = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent() // GroupRoutinesTests.swift
    .deletingLastPathComponent() // KithKitTests
    .deletingLastPathComponent() // Tests
    .deletingLastPathComponent() // Kit
    .deletingLastPathComponent() // ios
    .deletingLastPathComponent() // apps
    .appending(path: "serve/contract/host/fixtures")

private func fixture<T: Decodable>(_ name: String, as type: T.Type) throws -> T {
    let raw = try JSONSerialization.jsonObject(with: Data(contentsOf: fixtureDir.appending(path: name + ".json"))) as? [String: Any]
    return try JSONDecoder().decode(T.self, from: JSONSerialization.data(withJSONObject: raw?["body"] ?? [:]))
}

private func role(_ id: String, holder: String?, reserved: Bool = false) -> HostContract.RoomRole {
    HostContract.RoomRole(id: id, name: GroupRoutines.roleName(id), holder: holder, reserved: reserved)
}

private func routine(_ id: String, role: String, holder: String?, paused: Bool = false, nextAt: Int64? = nil,
                     last: HostContract.RoutineLastRun? = nil) -> HostContract.RoomRoutine {
    HostContract.RoomRoutine(id: id, room: "room1", role: role, holder: holder, name: id, task: "Do it.",
                             schedule: HostContract.RoutineSchedule(cron: "0 9 * * 1-5", trigger: nil, tz: nil), paused: paused, nextAt: nextAt, lastRun: last)
}

private struct FakeError: LocalizedError {
    var errorDescription: String?
}

/// A host that answers from a list of roles it keeps, and from routines it is given, or refuses them the way an old host does.
private final class FakeHost: GroupRoutinesHost, @unchecked Sendable {
    var roles: [HostContract.RoomRole]
    var routines: [HostContract.RoomRoutine]
    var routinesError: Error?
    var delay: Duration = .zero
    private(set) var roleCalls: [(role: String, agent: String?)] = []

    init(roles: [HostContract.RoomRole] = [], routines: [HostContract.RoomRoutine] = [], routinesError: Error? = nil) {
        self.roles = roles
        self.routines = routines
        self.routinesError = routinesError
    }

    func roomRoles(room: String) async throws -> HostContract.RoomRoles { HostContract.RoomRoles(room: room, roles: roles) }

    func setRoomRole(room: String, role: String, agent: String?) async throws -> HostContract.RoomRoles {
        roleCalls.append((role, agent))
        if delay != .zero { try await Task.sleep(for: delay) }
        let id = GroupRoutines.roleId(role)
        roles.removeAll { $0.id == id }
        if let agent { roles.append(HostContract.RoomRole(id: id, name: role, holder: agent, reserved: id == "lead")) }
        return HostContract.RoomRoles(room: room, roles: roles)
    }

    func roomRoutines(room: String?) async throws -> [HostContract.RoomRoutine] {
        if let routinesError { throw routinesError }
        return routines
    }

    func roomRoutineSave(room: String, id: String?, role: String, name: String, task: String, schedule: RoutineScheduleDraft) async throws -> HostContract.RoomRoutine? {
        if let routinesError { throw routinesError }
        return HostContract.RoomRoutine(id: id ?? "new", room: room, role: role, holder: roles.first { $0.id == role }?.holder, name: name, task: task,
                                        schedule: HostContract.RoutineSchedule(cron: "0 9 * * *"), paused: false)
    }

    func roomRoutine(room: String, id: String, op: HostContract.RoomRoutineOp) async throws -> HostContract.RoomRoutine? {
        guard op != .remove, var found = routines.first(where: { $0.id == id }) else { return nil }
        found.paused = op == .pause
        return found
    }

    func roomRoutineRuns(room: String, id: String, limit: Int64?) async throws -> [HostContract.RoomRoutineRun] { [] }
}

// MARK: the host's answers

@Test @MainActor func theRoleListRendersAsTheLineUnderEachAgentsName() throws {
    let roles = try fixture("roomRoles", as: HostContract.RoomRoles.self)
    let view = GroupRoles(roles: roles.roles)
    #expect(view.roleLine(for: "bot-planner") == "Lead")
    // An agent with several roles says them all, in the host's order.
    #expect(view.roleLine(for: "bot-scribe") == "Reporter, Reviewer")
    #expect(view.roleLine(for: "bot-other") == nil)
    #expect(view.holder(of: "Reporter") == "bot-scribe")
    #expect(view.holder(of: "  REPORTER ") == "bot-scribe")
}

@Test func aRoomWithNoRolesHasNoRoleLines() {
    let view = GroupRoles(roles: [], routines: [])
    #expect(view.roleLine(for: "bot-a") == nil)
    #expect(view.emptyRoles.isEmpty)
    #expect(view.choosable.isEmpty)
}

@Test func theRoutinesFixtureRendersRowsWithRoleAndLastRun() throws {
    let roles = try fixture("roomRoles", as: HostContract.RoomRoles.self).roles
    let routines = try fixture("roomRoutines", as: HostContract.RoomRoutines.self).routines
    let view = GroupRoles(roles: roles, routines: routines.filter { $0.room == "room1" })
    let brief = try #require(routines.first { $0.id == "daily-brief" })
    // Three hours after its last run.
    let now = Date(timeIntervalSince1970: 1_766_354_400 + 3 * 3600)
    #expect(view.rowLine(brief, now: now) == GroupRoutineLine(text: "Reporter · done 3 h ago", warning: false, dimmed: false))
}

@Test func aRoutineWhoseHolderIsNullHasNobody() throws {
    let routines = try fixture("roomRoutines", as: HostContract.RoomRoutines.self).routines
    let check = try #require(routines.first { $0.id == "hourly-check" })
    #expect(check.holder == nil)
    // Without the role list the routine's own word is the one there is.
    let alone = GroupRoles(roles: [], routines: [check], rolesKnown: false)
    #expect(alone.holder(of: check) == nil)
    #expect(alone.rowLine(check) == GroupRoutineLine(text: "Nobody is Reviewer", warning: true, dimmed: false))
    #expect(alone.emptyRoles == ["reviewer"])
    #expect(alone.whoLine(role: "reviewer") { $0 } == "Nobody now")
}

@Test func aRoleTheListDoesNotHoldIsEmptyEvenWhenTheRoutineStillNamesAHolder() {
    // roomRoles lists only held roles: the role was taken after the routines were read.
    let stale = routine("brief", role: "reporter", holder: "bot-scribe")
    let view = GroupRoles(roles: [role("lead", holder: "bot-planner", reserved: true)], routines: [stale])
    #expect(view.holder(of: stale) == nil)
    #expect(view.emptyRoles == ["reporter"])
    #expect(view.choosable.map(\.id) == ["lead", "reporter"])
    #expect(view.choosable.last?.holder == nil)
    #expect(view.rowLine(stale).text == "Nobody is Reporter")
}

@Test func theRoleListIsFresherThanARoutinesHolder() {
    // A hand-over's answer is the whole list; the routines are read again after it.
    let moved = routine("brief", role: "reporter", holder: "bot-old")
    let view = GroupRoles(roles: [role("reporter", holder: "bot-new")], routines: [moved])
    #expect(view.holder(of: moved) == "bot-new")
    #expect(view.emptyRoles.isEmpty)
    #expect(view.whoLine(role: "reporter") { "agent " + $0 } == "agent bot-new has it now")
}

@Test func leadNotAmongTheMembersHasNoHolderButStaysReserved() {
    let lead = HostContract.RoomRole(id: "lead", name: "Lead", holder: nil, reserved: true)
    let view = GroupRoles(roles: [lead], routines: [routine("wrap", role: "lead", holder: nil)])
    #expect(view.roleLine(for: "bot-planner") == nil)
    #expect(view.choosable == [GroupRole(id: "lead", name: "Lead", holder: nil, reserved: true)])
    #expect(view.emptyRoles == ["lead"])
}

@Test func rowLinesForEachKindOfLastRun() {
    let view = GroupRoles(roles: [role("lead", holder: "a")], routines: [])
    let at: Int64 = 1_766_354_400_000
    let now = Date(timeIntervalSince1970: Double(at) / 1000 + 2 * 86_400)
    func line(_ state: HostContract.RoutineRunState, paused: Bool = false) -> GroupRoutineLine {
        view.rowLine(routine("r", role: "lead", holder: "a", paused: paused, last: HostContract.RoutineLastRun(state: state, at: at)), now: now)
    }
    #expect(line(.done).text == "Lead · done 2 d ago")
    #expect(line(.failed) == GroupRoutineLine(text: "Lead · failed 2 d ago", warning: true, dimmed: false))
    #expect(line(.interrupted).warning)
    #expect(line(.skipped).text == "Lead · skipped 2 d ago")
    #expect(line(.stopped).text == "Lead · stopped 2 d ago")
    #expect(line(.running).text == "Lead · running now")
    #expect(line(.queued).text == "Lead · waiting to start")
    #expect(line(.done, paused: true) == GroupRoutineLine(text: "Lead · paused", warning: false, dimmed: true))
    #expect(view.rowLine(routine("r", role: "lead", holder: "a"), now: now).text == "Lead · never run")
}

@Test func eachRunNamesTheAgentThatRanIt() throws {
    let runs = try fixture("roomRoutineRuns", as: HostContract.RoomRoutineRuns.self).runs
    let words = runs.map { $0.words(agentName: $0.agent.map { _ in "scribe" }, role: "Reporter") }
    #expect(words.map(\.text) == ["scribe · running", "scribe", "Skipped · no Reporter", "scribe · interrupted"])
    #expect(words.map(\.warning) == [false, false, false, true])
    #expect(HostContract.RoomRoutineRun(id: "x", state: .failed, at: 0, agent: "a").words(agentName: "lab", role: "R") == ("lab · failed", true))
    #expect(HostContract.RoomRoutineRun(id: "x", state: .stopped, at: 0, agent: "a").words(agentName: "lab", role: "R").text == "lab · stopped")
    #expect(HostContract.RoomRoutineRun(id: "x", state: .queued, at: 0).words(agentName: nil, role: "R").text == "Waiting to start")
}

@Test func theRoutinePictureReadsTheHostsSchedule() throws {
    let routines = try fixture("roomRoutines", as: HostContract.RoomRoutines.self).routines
    let weekdays = try #require(routines.first { $0.id == "daily-brief" }?.asSchedule)
    #expect(weekdays.tile() == ScheduleTile(big: "9:00", top: "M–F"))
    let hourly = try #require(routines.first { $0.id == "hourly-check" }?.asSchedule)
    #expect(hourly.tile() == ScheduleTile(big: "1 h", top: "every"))
    #expect(hourly.paused)
}

@Test func theLastLineSaysWhereItPostsAndWhoSeesIt() {
    #expect(GroupRoutines.postsLine(room: "ProjSoc", people: ["Ben", "Mia"], firstRun: "Fri 18 Dec, 17:00") ==
        "Posts in ProjSoc, where Ben and Mia see it. First run Fri 18 Dec, 17:00.")
    #expect(GroupRoutines.postsLine(room: "ProjSoc", people: ["Ben"], firstRun: nil) == "Posts in ProjSoc, where Ben sees it.")
    #expect(GroupRoutines.postsLine(room: "ProjSoc", people: [], firstRun: nil) == "Posts in ProjSoc.")
    #expect(GroupRoutines.names(["Ben", "Mia", "Cy"]) == "Ben, Mia and Cy")
}

@Test func theDraftTravelsAsTheContractsFreeFormDraft() throws {
    var draft = RoutineScheduleDraft()
    draft.zone = "Australia/Sydney"
    draft.hour = 17
    guard case let .object(fields) = try HostContract.JSONValue(encoding: draft) else { Issue.record("not an object"); return }
    #expect(fields["kind"] == .string("cron"))
    #expect(fields["hour"] == .int(17))
    #expect(fields["zone"] == .string("Australia/Sydney"))
}

// MARK: hiding when the host has no group routines yet

@Test func theHostsNotAvailableAnswerIsRecognised() {
    #expect(GroupRoutines.isUnavailable(HostError.http(500, "Group routines are not available yet")))
    #expect(GroupRoutines.isUnavailable(FakeError(errorDescription: "group routines are not available yet.")))
    #expect(GroupRoutines.isUnavailable(HostError.http(404, "unknown method")))
    #expect(!GroupRoutines.isUnavailable(HostError.http(500, "Something else broke")))
    #expect(!GroupRoutines.isUnavailable(HostError.unreachable))
}

@Test @MainActor func notAvailableHidesRoutinesAndKeepsRoles() async {
    let host = FakeHost(roles: [role("lead", holder: "bot-planner", reserved: true)],
                        routinesError: HostError.http(500, GroupRoutines.unavailableText))
    let store = GroupRoutinesStore(room: "room1") { host }
    #expect(!store.showsRoutines)
    await store.load()
    #expect(!store.showsRoutines)
    #expect(store.routinesAvailable == false)
    #expect(store.error == nil)
    #expect(store.view.roleLine(for: "bot-planner") == "Lead")
}

@Test @MainActor func anotherFailureKeepsTheRoutinesSectionAndSaysWhy() async {
    let host = FakeHost(routines: [routine("a", role: "lead", holder: nil)])
    let store = GroupRoutinesStore(room: "room1") { host }
    await store.load()
    #expect(store.showsRoutines)
    host.routinesError = HostError.http(500, "disk full")
    await store.load()
    #expect(store.showsRoutines)
    #expect(store.routines.count == 1)
    #expect(store.error == "disk full")
}

@Test @MainActor func onlyThisRoomsRoutinesAreKept() async {
    var other = routine("elsewhere", role: "lead", holder: "a")
    other.room = "room2"
    let host = FakeHost(routines: [routine("here", role: "lead", holder: "a"), other])
    let store = GroupRoutinesStore(room: "room1") { host }
    await store.load()
    #expect(store.routines.map(\.id) == ["here"])
}

@Test func theLeadAnAgentHoldsIsNotTakenBackByATap() {
    let lead = GroupRole(id: "lead", name: "Lead", holder: "bot-a", reserved: true)
    #expect(!lead.canToggle(for: "bot-a"))
    // Another agent's page takes it over, and a lead nobody has can be given.
    #expect(lead.canToggle(for: "bot-b"))
    #expect(GroupRole(id: "lead", name: "Lead", holder: nil, reserved: true).canToggle(for: "bot-a"))
    // Any other role it holds is taken back as before.
    #expect(GroupRole(id: "reporter", name: "Reporter", holder: "bot-a", reserved: false).canToggle(for: "bot-a"))
}

// MARK: changing roles and routines

@Test @MainActor func aRoleChangeRendersFromTheAnswer() async throws {
    let host = FakeHost(roles: [role("reporter", holder: "bot-a")], routines: [routine("brief", role: "reporter", holder: "bot-a")])
    let store = GroupRoutinesStore(room: "room1") { host }
    await store.load()
    #expect(store.view.roleLine(for: "bot-a") == "Reporter")
    try await store.setRole("Reporter", agent: "bot-b")
    #expect(store.view.roleLine(for: "bot-a") == nil)
    #expect(store.view.roleLine(for: "bot-b") == "Reporter")
    // Nobody holds it after the role is taken: the routine says so.
    try await store.setRole("Reporter", agent: nil)
    #expect(store.view.emptyRoles == ["reporter"])
    #expect(host.roleCalls.map { $0.agent } == ["bot-b", nil])
}

@Test @MainActor func aSecondTapWhileAHandoverIsOnItsWayDoesNothing() async throws {
    let host = FakeHost(roles: [role("reporter", holder: "bot-a")])
    host.delay = .milliseconds(80)
    let store = GroupRoutinesStore(room: "room1") { host }
    async let first: Void = store.setRole("Reporter", agent: "bot-b")
    try await Task.sleep(for: .milliseconds(20))
    #expect(store.busy)
    await #expect(throws: CancellationError.self) { try await store.setRole("Reporter", agent: "bot-c") }
    try await first
    #expect(host.roleCalls.count == 1)
    #expect(!store.busy)
    #expect(store.view.holder(of: "reporter") == "bot-b")
}

@Test @MainActor func savingTwiceUnderOneIdReplacesRatherThanAdds() async throws {
    let host = FakeHost(roles: [role("reporter", holder: "bot-a")], routines: [])
    let store = GroupRoutinesStore(room: "room1") { host }
    await store.load()
    let draft = RoutineScheduleDraft()
    try await store.save(id: "daily", role: "reporter", name: "Daily", task: "One", schedule: draft)
    try await store.save(id: "daily", role: "reporter", name: "Daily", task: "Two", schedule: draft)
    #expect(store.routines.map(\.id) == ["daily"])
    #expect(store.routines.first?.task == "Two")
    #expect(store.showsRoutines)
}

@Test @MainActor func pausingAndRemovingUpdateTheList() async throws {
    let host = FakeHost(routines: [routine("a", role: "lead", holder: "x"), routine("b", role: "lead", holder: "x")])
    let store = GroupRoutinesStore(room: "room1") { host }
    await store.load()
    let paused = try await store.act("a", op: .pause)
    #expect(paused?.paused == true)
    #expect(store.routine("a")?.paused == true)
    let removed = try await store.act("b", op: .remove)
    #expect(removed == nil)
    #expect(store.routines.map(\.id) == ["a"])
}
