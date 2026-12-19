import Foundation
import Testing
@testable import KithKit
@testable import KithUI

@MainActor private func makeKeys(_ connectors: [InstalledConnector], available: [KithAvailableConnector]? = nil) -> (KeysStore, BotStore) {
    let suite = "KeysStoreRowsTests.\(UUID().uuidString)"
    let storage = SharedStore.Context(accountID: UUID().uuidString, suite: suite)
    let computer = Computer(id: UUID().uuidString, name: "Mac", signKey: "test")
    let store = BotStore(computer: computer, storage: storage) { FakeRemote(.ready(.direct)) }
    store.installedConnectors = connectors
    let keys = KeysStore(store: store)
    keys.available = available
    return (keys, store)
}

private func connector(_ id: String, _ name: String, kind: String = "remote", keys: [ConnectorKey] = [], auth: String? = nil) throws -> InstalledConnector {
    var c = try JSONDecoder().decode(InstalledConnector.self, from: Data(
        #"{"id":"\#(id)","name":"\#(name)","description":"","kind":"\#(kind)","keys":[]}"#.utf8))
    c.keyStatus = keys
    c.auth = auth
    return c
}

private let tokenSet = [ConnectorKey(name: "TOKEN", set: true)]
private let tokenMissing = [ConnectorKey(name: "TOKEN", set: false)]

@MainActor @Test func signedInOAuthConnectorWithNoKeysIsListed() throws {
    let (keys, store) = makeKeys(
        [try connector("notion-2", "Notion", auth: "signedIn")],
        available: [KithAvailableConnector(name: "notion-2", display: "Notion", auth: "signedIn", connected: ["ada", "scout"])])
    defer { store.retire() }
    let row = try #require(keys.connectorRows.first)
    #expect(keys.connectorRows.count == 1)
    #expect(keys.line(for: row) == "Signed in · ada, scout")
    #expect(keys.keychainEntries.isEmpty)
}

@Test func signOutIsOfferedOnlyForASignedInOAuthConnector() throws {
    #expect(try connector("n", "Notion", auth: "signedIn").canSignOut)
    #expect(try !connector("n", "Notion", auth: "signedOut").canSignOut)
    #expect(try !connector("g", "GitHub", keys: tokenSet, auth: "none").canSignOut)
    #expect(try !connector("composio-gmail", "Gmail", kind: "composio", auth: "signedIn").canSignOut)
}

@MainActor @Test func signedInOAuthWithNoHoldersIsNotInUse() throws {
    let (keys, store) = makeKeys([try connector("n", "Notion", auth: "signedIn")], available: [])
    defer { store.retire() }
    #expect(keys.line(for: keys.connectorRows[0]) == "Signed in · Not in use")
}

@MainActor @Test func signedOutConnectorLines() throws {
    let (keys, store) = makeKeys(
        [try connector("a", "Linear", auth: "signedOut"), try connector("b", "Slack", auth: "signedOut")],
        available: [KithAvailableConnector(name: "a", display: "Linear", auth: "signedOut", connected: ["ada", "scout"]),
                    KithAvailableConnector(name: "b", display: "Slack", auth: "signedOut", connected: [])])
    defer { store.retire() }
    #expect(keys.line(for: keys.connectorRows[0]) == "Signed out · ada, scout")
    #expect(keys.line(for: keys.connectorRows[1]) == "Signed out")
}

@MainActor @Test func keyConnectorLines() throws {
    let (keys, store) = makeKeys(
        [try connector("a", "Alpha", keys: tokenSet, auth: "none"), try connector("b", "Beta", keys: tokenSet),
         try connector("c", "Gamma", keys: tokenMissing), try connector("d", "Delta", keys: tokenMissing)],
        available: [KithAvailableConnector(name: "a", display: "Alpha", connected: ["ada", "scout"]),
                    KithAvailableConnector(name: "b", display: "Beta", connected: []),
                    KithAvailableConnector(name: "c", display: "Gamma", connected: ["ada", "scout"]),
                    KithAvailableConnector(name: "d", display: "Delta", connected: [])])
    defer { store.retire() }
    func line(_ id: String) -> String { keys.line(for: keys.connectorRows.first { $0.id == id }!) }
    #expect(line("a") == "Key · ada, scout")
    #expect(line("b") == "Key · Not in use")
    #expect(line("c") == "Key not set · ada, scout")
    #expect(line("d") == "Key not set")
}

@MainActor @Test func holdersUnreadShowOnlyHow() throws {
    let (keys, store) = makeKeys([try connector("a", "Alpha", keys: tokenSet), try connector("b", "Beta", auth: "signedIn"), try connector("c", "Gamma", auth: "signedOut")])
    defer { store.retire() }
    #expect(keys.available == nil)
    #expect(keys.connectorRows.map { keys.line(for: $0) } == ["Signed out", "Key", "Signed in"])
}

@MainActor @Test func composioAndKeylessWithoutSignInAreHidden() throws {
    let (keys, store) = makeKeys([
        try connector("composio-gmail", "Gmail", kind: "composio", auth: "signedIn"),
        try connector("plain", "Plain", auth: "none"),
        try connector("old", "Old"),
        try connector("kept", "Kept", keys: tokenSet),
    ])
    defer { store.retire() }
    #expect(keys.connectorRows.map(\.id) == ["kept"])
}

@MainActor @Test func signedOutFirstThenNameThenOAuthAboveKey() throws {
    let (keys, store) = makeKeys([
        try connector("z-key", "Zed", keys: tokenSet),
        try connector("n-key", "Notion", keys: tokenSet),
        try connector("n-oauth", "Notion", auth: "signedIn"),
        try connector("b", "bravo", auth: "signedIn"),
        try connector("out", "Zulu", auth: "signedOut"),
    ])
    defer { store.retire() }
    #expect(keys.connectorRows.map(\.id) == ["out", "b", "n-oauth", "n-key", "z-key"])
}

@MainActor @Test func serviceLines() throws {
    let (keys, store) = makeKeys([])
    defer { store.retire() }
    func record(_ account: String, agents: [String]) -> KeyRecord {
        KeyRecord(profile: "notion/" + account, service: "notion", account: account, owner: "kai", vars: ["NOTION_TOKEN"], agents: agents, lastUsed: nil)
    }
    #expect(keys.line(forService: [record("library", agents: ["ada"])]) == "Key · ada")
    #expect(keys.line(forService: [record("library", agents: [])]) == "Key · Not in use")
    #expect(keys.line(forService: [record("library", agents: ["ada"]), record("work", agents: [])]) == "Keys · library, work")
}

@MainActor @Test func serviceSiteCoversEveryShippedServiceAndIgnoresCaseAndSpaces() {
    #expect(KeysStore.serviceSite("discord") == "discord.com")
    #expect(KeysStore.serviceSite("Discord") == "discord.com")
    #expect(KeysStore.serviceSite("grok") == "x.ai")
    #expect(KeysStore.serviceSite("One Password") == "1password.com")
    #expect(KeysStore.serviceSite("nothing-we-ship") == nil)
}

@MainActor @Test func serviceNameSpellsOnePasswordOpenRouterAndDeepSeek() {
    #expect(KeysStore.serviceName("onepassword") == "1Password")
    #expect(KeysStore.serviceName("openrouter") == "OpenRouter")
    #expect(KeysStore.serviceName("deepseek") == "DeepSeek")
}
