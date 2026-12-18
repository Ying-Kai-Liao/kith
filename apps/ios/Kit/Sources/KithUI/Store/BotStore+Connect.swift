import KithKit

/// The Connect card's calls (`cards/connect.rs`). Each returns the card as the host now has it, and puts it in the
/// chat, so the card in the thread and the one in Your turn both read the same entry. Nothing here keeps a token or a
/// key: a key app's fields go to the host in one call and are not stored.
extension BotStore {
    /// Begins what the card needs. A card the host settled at once (a grant, an app already ready) is read back and kept.
    public func connectStart(_ entry: Entry) async throws -> ConnectStep {
        #if DEBUG
        if DemoScreens.active { try await Task.sleep(for: .milliseconds(600)); return .done }
        #endif
        let started = try await withLink { try await $0.connectStart(entryId: entry.id) }
        let step = ConnectStep(started)
        if case .done = step { _ = try await connectCheck(entry) }
        return step
    }

    /// Re-reads the app and settles the card; safe to repeat. True once the card is not waiting any more.
    @discardableResult
    public func connectCheck(_ entry: Entry) async throws -> Bool {
        #if DEBUG
        if DemoScreens.active { return false }
        #endif
        let settled = try await withLink(replay: true) { try await $0.connectCheck(entryId: entry.id) }
        upsert(settled)
        let done = ConnectWords.resolved(settled) != nil
        if done { await feed.loadAsks() }
        return done
    }

    /// Sends a key app's fields.
    public func connectFields(_ entry: Entry, mode: String, fields: [String: String]) async throws {
        #if DEBUG
        if DemoScreens.active { try await Task.sleep(for: .milliseconds(600)); return }
        #endif
        let settled = try await withLink { try await $0.connectFields(entryId: entry.id, mode: mode, fields: fields) }
        upsert(settled)
        await feed.loadAsks()
    }

    /// What the Connect card calls, on this computer.
    var connectActions: (Entry) -> ConnectActions {
        { [unowned self] entry in
            ConnectActions(
                computer: hostName,
                grant: { self.respond(entry, option: ConnectWords.connectOption) },
                deny: { self.respond(entry, option: ConnectWords.denyOption) },
                start: { try await self.connectStart(entry) },
                check: { try await self.connectCheck(entry) },
                fields: { mode, values in try await self.connectFields(entry, mode: mode, fields: values) })
        }
    }
}
