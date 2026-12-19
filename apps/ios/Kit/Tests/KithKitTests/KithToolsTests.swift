import Foundation
import Testing
@testable import KithKit

@Test func theAgentsConnectorsKeepOnlyWhatItHoldsWithTheCLIsStatus() throws {
    let json = """
    {"connectors":[
      {"name":"notion","status":"ok","declared":true},
      {"name":"slack","status":"signed out","profile":"team"},
      {"name":"github","status":"missing secrets","missing":["GITHUB_TOKEN"]},
      {"name":"old","status":"unknown service"},
      {"name":"linear","status":"not granted"},
      {"name":"asana","status":"not granted","declared":true},
      {"description":"no name"}],"skills":[]}
    """
    let tools = try JSONDecoder().decode(KithAgentTools.self, from: Data(json.utf8))
    #expect(tools.connectors.map(\.name) == ["notion", "slack", "github", "old", "asana"])
    #expect(tools.connectors.map(\.statusText) == ["Ready", "Signed out", "Needs a key: GITHUB_TOKEN", "Gone", "Not granted"])
    // A declared one the agent was never given stays, as something to connect; an undeclared one is only in the catalogue.
    #expect(tools.connectors.map(\.isGranted) == [true, true, true, true, false])
    #expect(tools.connectors[0].declared)
    #expect(tools.connectors[1].profile == "team")
    #expect(tools.connectorsError == nil)
}

@Test func aConnectorWithoutAStatusIsReadyAndAnErrorComesThrough() throws {
    let json = #"{"connectors":[{"name":"a"}],"connectorsError":"kith broke"}"#
    let tools = try JSONDecoder().decode(KithAgentTools.self, from: Data(json.utf8))
    #expect(tools.connectors.first?.isReady == true)
    #expect(tools.connectorsError == "kith broke")
    let empty = try JSONDecoder().decode(KithAgentTools.self, from: Data("{}".utf8))
    #expect(empty.connectors.isEmpty)
}

@Test func theAvailableConnectorsNameWhoHasThem() throws {
    let json = #"[{"name":"notion","display":"Notion","auth":"oauth","connected":["coder"]},{"name":"x"}]"#
    let rows = try JSONDecoder().decode([KithAvailableConnector].self, from: Data(json.utf8))
    #expect(rows.map(\.title) == ["Notion", "x"])
    #expect(rows[0].connected == ["coder"])
    #expect(rows[1].connected.isEmpty)
}

@Test func aStatusIsOneWordForTheRowAndHoldersComeFromTheAvailableList() throws {
    let json = """
    {"connectors":[{"name":"a","status":"ok"},{"name":"b","status":"signed out"},
      {"name":"c","status":"missing secrets","missing":["K"]},{"name":"d","status":"no such profile"}]}
    """
    let tools = try JSONDecoder().decode(KithAgentTools.self, from: Data(json.utf8))
    #expect(tools.connectors.map(\.statusWord) == ["Ready", "Signed out", "Needs a key", "Gone"])
    let rows = [KithAvailableConnector(name: "notion", connected: ["coder", "nova"]), KithAvailableConnector(name: "x")]
    #expect(rows.holders(of: "notion") == ["coder", "nova"])
    #expect(rows.holders(of: "x").isEmpty)
    #expect(rows.holders(of: "missing").isEmpty)
}
