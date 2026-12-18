import Foundation

/// Connect cards (serve/host/src/cards/connect.rs): the owner's, over the E2E channel. None of these carries a token;
/// a key app's fields go to the host and are not kept here.
public extension HostClient {
    /// Begins what the card needs: a sign-in link, the fields a key app takes, or (a grant, or an app already
    /// ready) the card settled at once.
    func connectStart(entryId: String) async throws -> HostContract.ConnectStarted {
        try await call(.connectStart, HostContract.ConnectStartParams(entryId: entryId), timeout: 30)
    }

    /// Re-reads the app and settles the card; safe to repeat. The entry is the card as it is now.
    func connectCheck(entryId: String) async throws -> Entry {
        struct Res: Decodable { var entry: Entry }
        let res: Res = try await call(.connectCheck, HostContract.ConnectCheckParams(entryId: entryId), timeout: 30)
        return res.entry
    }

    /// Sends a key app's fields (`mode` from `connectStart`).
    func connectFields(entryId: String, mode: String, fields: [String: String]) async throws -> Entry {
        struct Res: Decodable { var entry: Entry }
        let body = HostContract.ConnectFieldsParams(entryId: entryId, mode: mode, fields: .object(fields.mapValues { .string($0) }))
        let res: Res = try await call(.connectFields, body, timeout: 60)
        return res.entry
    }
}
