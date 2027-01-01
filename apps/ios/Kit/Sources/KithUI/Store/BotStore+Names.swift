import KithKit
import Foundation

/// Keeping the names of other people current. A name changes without any line changing: the host sends one `resync`.
extension BotStore {
    /// After the owner renamed someone here: the `resync` that follows may lag behind the page.
    public func refreshNames() async { await readPeopleNames() }

    /// The owner's list of people, which every sender is looked up in first. A host from before invites has none.
    func readPeopleNames() async {
        guard isOwner, let client, let list = try? await client.listedPeople() else { return }
        setPeople(list)
    }

    /// The open chat's lines again: a `resync` moves no rev, so the event stream brings none of them.
    func rereadHistory(_ botId: String) async {
        if myRooms[botId] != nil { return await loadRoom(botId) }
        guard let client, let list = try? await client.history(botId: botId, beforeSeq: Int64.max, limit: 100) else { return }
        for entry in list { upsert(entry) }
    }
}
