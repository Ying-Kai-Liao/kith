// The owner's switch for a person's routines (checks and reminders) with a shared agent: `guestRoutines` reads it,
// `setGuestRoutines` sets it. The host sends no event for a change, so every sheet and page reads when it opens.

import Foundation
import KithKit

/// What the owner's screens ask of the computer.
public protocol GuestRoutinesHost: Sendable {
    func guestRoutines(agent: String?, person: String?) async throws -> HostContract.GuestRoutines
    func setGuestRoutines(agent: String, person: String, on: Bool) async throws -> HostContract.GuestRoutine
}

extension HostClient: GuestRoutinesHost {}

/// Stands in where no computer can answer: every call is "unknown method", so the switch stays away.
public struct NoGuestRoutinesHost: GuestRoutinesHost {
    public init() {}
    public func guestRoutines(agent: String?, person: String?) async throws -> HostContract.GuestRoutines { throw HostError.http(404, "unknown method") }
    public func setGuestRoutines(agent: String, person: String, on: Bool) async throws -> HostContract.GuestRoutine { throw HostError.http(404, "unknown method") }
}

/// Asks for the client at each call, so a screen can make its model before the client is there. A stand-in swapped in
/// later would read as an old host meanwhile, and Stop sharing would skip its question.
public struct LiveGuestRoutinesHost: GuestRoutinesHost {
    private let client: @MainActor @Sendable () -> HostClient?

    public init(client: @escaping @MainActor @Sendable () -> HostClient?) { self.client = client }

    private func current() async throws -> HostClient {
        guard let client = await client() else { throw HostError.unreachable }
        return client
    }

    public func guestRoutines(agent: String?, person: String?) async throws -> HostContract.GuestRoutines {
        try await current().guestRoutines(agent: agent, person: person)
    }

    public func setGuestRoutines(agent: String, person: String, on: Bool) async throws -> HostContract.GuestRoutine {
        try await current().setGuestRoutines(agent: agent, person: person, on: on)
    }
}

@MainActor
@Observable
public final class GuestRoutinesModel {
    /// Why Stop sharing asks first: how many routines end, or that the computer couldn't say.
    public enum StopQuestion: Equatable, Sendable {
        case kept(Int)
        case unknown
    }

    private struct Failure {
        var agent: String
        var person: String
        var message: String
    }

    private var rows: [HostContract.GuestRoutine] = []
    /// The host has answered once. Until then nothing is drawn: off would be a guess.
    public private(set) var answered = false
    public private(set) var unsupported = false
    public private(set) var busy = false
    private var failure: Failure?
    /// Counts the starts and ends of changes, to drop a read a change overtook.
    private var changes = 0

    private let host: any GuestRoutinesHost

    public init(host: any GuestRoutinesHost) { self.host = host }

    public init(host: any GuestRoutinesHost, shares: [HostContract.GuestRoutine]) {
        self.host = host
        rows = shares
        answered = true
    }

    /// A failed read is silent and keeps what the host said before.
    public func load(agent: String) async {
        let before = changes
        do {
            let said = try await host.guestRoutines(agent: agent, person: nil).shares
            unsupported = false
            answered = true
            guard before == changes else { return }
            rows = rows.filter { $0.agent != agent } + said
        } catch {
            if KithScheduleListing.isUnknownMethod(error) { markUnsupported() }
        }
    }

    public func row(agent: String, person: String) -> HostContract.GuestRoutine? {
        rows.first { $0.agent == agent && $0.person == person }
    }

    public func error(agent: String, person: String) -> String? {
        failure.flatMap { $0.agent == agent && $0.person == person ? $0.message : nil }
    }

    public func clearError() { failure = nil }

    public func stoppedLine(agent: String, person: String, name: String) -> String? {
        guard let row = row(agent: agent, person: person), !row.on, let kept = row.kept, kept > 0 else { return nil }
        return GuestRoutineWords.stopped(Int(kept), person: name)
    }

    /// Sets the switch. True when the computer holds what was asked. `name` and `computer` are for the failure's words.
    @discardableResult
    public func set(_ on: Bool, agent: String, person: String, name: String, computer: String) async -> Bool {
        guard !busy else { return false }
        busy = true
        changes += 1
        defer {
            busy = false
            changes += 1
        }
        failure = nil
        func fail(_ message: String) -> Bool {
            failure = Failure(agent: agent, person: person, message: message)
            return false
        }
        do {
            put(try await host.setGuestRoutines(agent: agent, person: person, on: on))
            answered = true
            return true
        } catch {
            if KithScheduleListing.isUnknownMethod(error) {
                markUnsupported()
                return false
            }
            if let refusal = error as? HostError, !refusal.isTransient { return fail(OwnAccountsModel.say(refusal)) }
            // No reply: the change may have landed, so ask what holds now.
            do {
                let said = try await host.guestRoutines(agent: agent, person: person).shares
                said.forEach(put)
                if row(agent: agent, person: person)?.on == on { return true }
                return fail(on ? GuestRoutineWords.failedOn : GuestRoutineWords.failedOff(name))
            } catch {
                return fail(GuestRoutineWords.unreached(computer))
            }
        }
    }

    /// Read at the tap, so routines made since the page opened count. Only an old host, or a count of none, stops
    /// without asking.
    public func stopQuestion(agent: String, person: String) async -> StopQuestion? {
        do {
            let said = try await host.guestRoutines(agent: agent, person: person).shares
            answered = true
            guard let row = said.first(where: { $0.agent == agent && $0.person == person }) else { return nil }
            put(row)
            guard let kept = row.kept else { return .unknown }
            return kept > 0 ? .kept(Int(kept)) : nil
        } catch {
            guard KithScheduleListing.isUnknownMethod(error) else { return .unknown }
            markUnsupported()
            return nil
        }
    }

    private func put(_ row: HostContract.GuestRoutine) {
        if let i = rows.firstIndex(where: { $0.agent == row.agent && $0.person == row.person }) {
            rows[i] = row
        } else {
            rows.append(row)
        }
    }

    private func markUnsupported() {
        unsupported = true
        answered = false
        rows = []
    }
}

/// The words of the routines switch (designer's spec, spec-routines-switch). No pronouns.
public enum GuestRoutineWords {
    public static let line = "Checks and reminders count toward your usage"
    public static let failedOn = "Couldn't turn this on. Try again."

    public static func title(_ person: String) -> String { "Routines for \(PersonName.mention(person))" }

    public static func stopped(_ kept: Int, person: String) -> String {
        kept == 1
            ? "\(OwnAccountWords.possessive(PersonName.sentence(person))) routine is stopped. It goes on when you turn this on."
            : "\(OwnAccountWords.possessive(PersonName.sentence(person))) \(kept) routines are stopped. They go on when you turn this on." // pronoun-ok: the routines, not a person
    }

    public static func failedOff(_ person: String) -> String {
        "Couldn't turn this off. \(OwnAccountWords.possessive(PersonName.sentence(person))) routines are still on. Try again."
    }

    public static func unreached(_ computer: String) -> String { "Couldn't reach \(computer). This may not have changed." }

    public static func stopTitle(person: String, agent: String) -> String { "Stop sharing \(agent) with \(PersonName.mention(person))?" }

    public static func stopMessage(_ question: GuestRoutinesModel.StopQuestion, person: String, agent: String) -> String {
        switch question {
        case .kept(1):
            "\(OwnAccountWords.possessive(PersonName.sentence(person))) routine with \(agent) ends for good. Sharing again doesn't bring it back."
        case let .kept(n):
            "\(OwnAccountWords.possessive(PersonName.sentence(person))) \(n) routines with \(agent) end for good. Sharing again doesn't bring them back." // pronoun-ok: the routines, not a person
        case .unknown:
            "Any routines \(PersonName.mention(person)) has with \(agent) end for good. Sharing again doesn't bring them back." // pronoun-ok: the routines, not a person
        }
    }

    /// Sets the switches asked for after a new share (nil: not asked for), each whatever the other did, and says what
    /// didn't turn on.
    @MainActor
    public static func afterShare(agent: String, person: String,
                                  routines: (@MainActor () async -> Bool)?,
                                  accounts: (@MainActor () async -> Bool)?) async -> String? {
        let routinesOn = await routines?() ?? true
        let accountsOn = await accounts?() ?? true
        let theirs = "\(OwnAccountWords.possessive(PersonName.mention(person))) accounts"
        let failed: String
        switch (routinesOn, accountsOn) {
        case (true, true): return nil
        case (false, true): failed = "routines didn't turn on. Turn the switch on"
        case (true, false): failed = "\(theirs) didn't turn on. Turn the switch on"
        case (false, false): failed = "routines and \(theirs) didn't turn on. Turn the switches on"
        }
        return "Shared \(agent) with \(PersonName.mention(person)), but \(failed) to try again."
    }
}
