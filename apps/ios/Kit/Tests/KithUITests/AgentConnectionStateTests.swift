import KithKit
import Testing
@testable import KithUI

private func connector(_ name: String, _ status: String, missing: [String] = []) -> KithAgentConnector {
    KithAgentConnector(name: name, description: "About \(name)", status: status, missing: missing)
}

@Test func statusWordsMapToTheFiveStates() {
    #expect(connector("a", "ok").connectionState == .connected)
    #expect(connector("a", "not granted").connectionState == .notConnected)
    #expect(connector("a", "signed out").connectionState == .signedOut)
    #expect(connector("a", "missing secrets").connectionState == .needsKey)
    #expect(connector("a", "unknown service").connectionState == .gone)
    #expect(connector("a", "no such profile").connectionState == .gone)
    #expect(connector("a", "something new").connectionState == .other)
}

@Test func eachStateSaysItsPillAndLine() {
    #expect(ConnectionState.notConnected.pill == "Connect")
    #expect(ConnectionState.signedOut.pill == "Reconnect")
    #expect(ConnectionState.needsKey.pill == "Add key")
    #expect(ConnectionState.connected.pill == nil)
    #expect(ConnectionState.gone.pill == nil)
    #expect(connector("a", "not granted").connectionDetail(agent: "Personal") == "Personal asks for it")
    #expect(connector("a", "signed out").connectionDetail(agent: "Personal") == "Sign in to use it")
    #expect(connector("a", "missing secrets", missing: ["NOTION_TOKEN"]).connectionDetail(agent: "Personal") == "Needs NOTION_TOKEN")
    #expect(connector("a", "unknown service").connectionDetail(agent: "Personal") == "Not on this Mac any more")
}

@Test @MainActor func problemsComeFirstAndOnlySignedOutMakesTheBanner() {
    let all = [connector("a", "ok"), connector("b", "not granted"), connector("c", "ok"), connector("d", "signed out")]
    #expect(AgentConnectionsSection.ordered(all).map(\.name) == ["b", "d", "a", "c"])
    #expect(ConnectionLine.firstProblem(all)?.name == "d")
    #expect(ConnectionLine.firstProblem([connector("a", "ok"), connector("b", "not granted")]) == nil)
}
