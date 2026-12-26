#if DEBUG
import Foundation
import KithKit

/// The `share-routines-*` demos: Ben's routines switch with Ada. Pip is an agent Ben doesn't have, for the first share.
/// No host: fixed answers, and `-failed` never gets a reply to a change.
struct DemoGuestRoutinesHost: GuestRoutinesHost {
    var rows: [HostContract.GuestRoutine] = []
    var noReply = false

    func guestRoutines(agent: String?, person: String?) async throws -> HostContract.GuestRoutines {
        .init(shares: rows.filter { (agent == nil || $0.agent == agent) && (person == nil || $0.person == person) })
    }

    func setGuestRoutines(agent: String, person: String, on: Bool) async throws -> HostContract.GuestRoutine {
        if noReply { throw HostError.unreachable }
        return .init(agent: agent, person: person, on: on, kept: 2)
    }
}

extension DemoScreens {
    @MainActor
    public static var guestRoutines: GuestRoutinesModel? {
        guard let name, name.hasPrefix("share-routines-") else { return nil }
        let rows = [HostContract.GuestRoutine(agent: "ada", person: "ben", on: name != "share-routines-page-off", kept: 2)]
        let model = GuestRoutinesModel(host: DemoGuestRoutinesHost(rows: rows, noReply: name == "share-routines-failed"), shares: rows)
        if name == "share-routines-failed" {
            Task { await model.set(false, agent: "ada", person: "ben", name: "Ben", computer: "Studio Mac") }
        }
        return model
    }
}
#endif
