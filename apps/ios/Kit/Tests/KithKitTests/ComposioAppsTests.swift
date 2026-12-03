import Foundation
import Testing
@testable import KithKit

private func page(_ json: String) throws -> ComposioAppsPage {
    try JSONDecoder().decode(ComposioAppsPage.self, from: Data(json.utf8))
}

@Test func toolkitRowKeepsTheAccountLabelInsideTheConnection() throws {
    let p = try page(#"""
    {"items":[{"slug":"gmail","name":"Gmail","description":"Email. Send and read.","connection":{"id":"c1","status":"active","accountLabel":"kai@example.com"},"needsSignIn":null},
              {"slug":"slack","name":"Slack"}],"nextCursor":"p2"}
    """#)
    #expect(p.items[0].account == "kai@example.com")
    #expect(p.items[0].state == .connected)
    #expect(p.items[1].state == .notConnected)
    #expect(p.items[1].account == nil)
    #expect(p.next == "p2")
}

@Test func signedOutAndExpiredRowsNeedSigningIn() throws {
    let p = try page(#"{"items":[{"slug":"x","name":"X","connection":{"id":"c","status":"expired"},"needsSignIn":true}]}"#)
    #expect(p.items[0].state == .signedOut)
    #expect(p.next == nil)
}

@Test func anEmptyCursorMeansTheEnd() throws {
    #expect(try page(#"{"items":[],"nextCursor":""}"#).next == nil)
    #expect(try page(#"{"items":[],"nextCursor":null}"#).next == nil)
}

@Test func appendingAPageDropsRepeatedAppsAndMovesTheCursor() throws {
    var first = try page(#"{"items":[{"slug":"a","name":"A"},{"slug":"b","name":"B"}],"nextCursor":"p2"}"#)
    first.append(try page(#"{"items":[{"slug":"b","name":"B"},{"slug":"c","name":"C"}],"nextCursor":""}"#))
    #expect(first.items.map(\.slug) == ["a", "b", "c"])
    #expect(first.next == nil)
}

@Test func installedRowsDecodeTheAccountAndNeedsSignInNull() throws {
    let json = #"""
    [{"id":"composio-gmail","name":"Gmail","description":"","kind":"composio","keys":[],"auth":"signedIn","needsSignIn":null,"accountLabel":"kai@example.com"},
     {"id":"composio-slack","name":"Slack","description":"","kind":"composio","keys":[],"auth":"signedOut","needsSignIn":true,"accountLabel":null}]
    """#
    let rows = try JSONDecoder().decode([InstalledConnector].self, from: Data(json.utf8))
    let gmail = try #require(ComposioApp(installed: rows[0]))
    #expect(gmail.slug == "gmail")
    #expect(gmail.account == "kai@example.com")
    #expect(gmail.state == .connected)
    let slack = try #require(ComposioApp(installed: rows[1]))
    #expect(slack.state == .signedOut)
    #expect(slack.account == nil)
    #expect(ComposioApp(installed: InstalledConnector(id: "notion", name: "Notion", description: "", registryName: nil, kind: "local", command: nil, url: nil, keys: [])) == nil)
}

@Test func theFirstSentenceIsTheRowsSubtitle() {
    #expect(ComposioWords.firstSentence("Send and read email. Manage labels too.") == "Send and read email.")
    #expect(ComposioWords.firstSentence("No full stop here") == "No full stop here")
    #expect(ComposioWords.firstSentence("Version 2.0 is out. Yes") == "Version 2.0 is out.")
    #expect(ComposioWords.firstSentence(nil) == "")
}

@Test func theDisconnectDialogNamesWhoLosesTheApp() {
    #expect(ComposioWords.disconnectMessage(app: "Gmail", agents: ["scout", "personal"]) == "Composio forgets your Gmail sign-in. scout and personal lose it.")
    #expect(ComposioWords.disconnectMessage(app: "Gmail", agents: ["scout"]) == "Composio forgets your Gmail sign-in. scout loses it.")
    #expect(ComposioWords.disconnectMessage(app: "Gmail", agents: []) == "Composio forgets your Gmail sign-in. No agent uses it now.")
}

@Test func theRemoveKeyDialogNamesWhoLosesWhat() {
    #expect(ComposioWords.removeKeyMessage(agents: ["scout"], apps: ["Gmail", "Slack", "Notion"]) == "scout loses Gmail, Slack and Notion until you add a key again.")
    #expect(ComposioWords.removeKeyMessage(agents: [], apps: ["Gmail"]) == "Agents lose Gmail until you add a key again.")
    #expect(ComposioWords.removeKeyMessage(agents: ["scout"], apps: []) == "No apps are connected through it.")
}

@Test func aDisconnectThatLeftOnlyGrantsCountsAsGone() {
    #expect(ComposioWords.disconnectedButLeft("Disconnected, but Kith couldn't take it from scout. Kith will finish this by itself."))
    #expect(!ComposioWords.disconnectedButLeft("Couldn't disconnect: Composio is down. Nothing changed."))
    #expect(ComposioWords.finishedBadly("inactive") && !ComposioWords.finishedBadly("initiated"))
}
