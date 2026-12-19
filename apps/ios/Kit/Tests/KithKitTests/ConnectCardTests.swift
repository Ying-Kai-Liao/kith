import Foundation
import Testing
@testable import KithKit

private func entry(_ data: String) throws -> Entry {
    let json = #"{"id":"e1","botId":"b","kind":"permission","seq":1,"rev":1,"turn":1,"createdAt":1,"updatedAt":1,"data":\#(data)}"#
    return try JSONDecoder().decode(Entry.self, from: Data(json.utf8))
}

private func card(plan: String = "signin", state: String = "pending", status: String = "pending", account: String? = nil) throws -> Entry {
    let acct = account.map { #","account":"\#($0)""# } ?? ""
    return try entry(#"{"status":"\#(status)","card":"connect","tool":"request_connection","connect":{"service":"composio-googlecalendar","title":"Google Calendar","kind":"composio","plan":"\#(plan)","agent":"personal","why":"To check your week.","state":"\#(state)"\#(acct)}}"#)
}

@Test func aConnectCardDecodesItsRequest() throws {
    let e = try card(plan: "grant", account: "kai@example.com")
    #expect(e.data.isConnectCard)
    #expect(e.data.connect?.grants == true && e.data.connect?.account == "kai@example.com")
}

@Test func anOldPermissionWithoutConnectDataStaysAPermissionCard() throws {
    let e = try entry(#"{"status":"pending","card":"connect","tool":"request_connection"}"#)
    #expect(!e.data.isConnectCard)
}

@Test func theWordsFollowThePlan() throws {
    let grant = try #require(card(plan: "grant").data.connect)
    let signin = try #require(card(plan: "signin").data.connect)
    #expect(ConnectWords.heading(grant, agent: "Sam") == "Give Sam access to Google Calendar")
    #expect(ConnectWords.heading(signin, agent: "Sam") == "Connect Google Calendar")
    #expect(ConnectWords.primary(grant) == "Give access" && ConnectWords.primary(signin) == "Connect")
    #expect(ConnectWords.caption(signin, agent: "Sam") == "Only Sam gets this connection.")
    #expect(ConnectWords.failed(signin) == "Couldn\u{2019}t connect Google Calendar. Nothing changed.")
    #expect(ConnectWords.offline(computer: "Studio") == "Studio is offline. Try again when it\u{2019}s back.")
}

@Test func theCaptionCarriesTheAccountLabelWhenSet() throws {
    let r = try #require(card(account: "kai@example.com").data.connect)
    #expect(ConnectWords.caption(r, agent: "Sam") == "Only Sam gets this connection. kai@example.com")
}

@Test func aSettledCardReadsConnectedOrNotConnected() throws {
    #expect(ConnectWords.resolved(try card()) == nil)
    #expect(ConnectWords.resolved(try card(state: "connected", status: "answered"))?.text == "Connected")
    #expect(ConnectWords.resolved(try card(state: "connected", status: "answered"))?.connected == true)
    #expect(ConnectWords.resolved(try card(state: "denied", status: "answered"))?.text == "Not connected")
    #expect(ConnectWords.resolved(try card(status: "expired"))?.connected == false)
}

@Test func aConnectCardNeverFolds() throws {
    #expect(CardFold.of(try card()) == nil)
    #expect(CardFold.of(try card(state: "connected", status: "answered")) == nil)
    #expect(CardFold.of(try card(state: "denied", status: "answered")) == nil)
}

@Test func theStartStepReadsRedirectFieldsAndDone() throws {
    let started = { (json: String) throws -> HostContract.ConnectStarted in
        try JSONDecoder().decode(HostContract.ConnectStarted.self, from: Data(json.utf8))
    }
    if case .signIn(let url) = ConnectStep(try started(#"{"status":"redirect","url":"https://example.com/go"}"#)) {
        #expect(url.absoluteString == "https://example.com/go")
    } else { Issue.record("expected a sign-in step") }
    if case .fields(let mode, let fields) = ConnectStep(try started(#"{"status":"needsFields","mode":"API_KEY","fields":[{"name":"api_key","label":"API key","secret":true,"required":true}]}"#)) {
        #expect(mode == "API_KEY" && fields.map(\.name) == ["api_key"] && fields[0].secret)
    } else { Issue.record("expected fields") }
    if case .done = ConnectStep(try started(#"{"status":"done"}"#)) {} else { Issue.record("expected done") }
}
