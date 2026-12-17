import Foundation
import Testing
@testable import KithKit
@testable import KithUI

@MainActor @Test func keychainCountsSetConnectorKeysButNotOnePasswordOnes() throws {
    let suite = "KeychainEntriesTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = Computer(id: UUID().uuidString, name: "Mac", signKey: "test")
    let store = BotStore(computer: computer, storage: storage) { FakeRemote(.ready(.direct)) }
    defer { store.retire() }
    func connector(_ id: String, _ keys: [ConnectorKey], auth: String? = nil) throws -> InstalledConnector {
        var c = try JSONDecoder().decode(InstalledConnector.self, from: Data(
            #"{"id":"\#(id)","name":"\#(id)","description":"","kind":"remote","keys":[]}"#.utf8))
        c.keyStatus = keys
        c.auth = auth
        return c
    }
    store.installedConnectors = [
        try connector("a", [ConnectorKey(name: "TOKEN", set: true), ConnectorKey(name: "SECRET", set: true, op: true), ConnectorKey(name: "EXTRA", set: false)]),
        // Signed out: its set key still counts, and it sorts first.
        try connector("b", [ConnectorKey(name: "TOKEN", set: true)], auth: "signedOut"),
    ]
    let entries = KeysStore(store: store).keychainEntries
    #expect(entries.map(\.id) == ["b:TOKEN", "a:TOKEN"])
}
