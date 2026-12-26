import Foundation
import Testing
@testable import KithKit

// A group routine's answer in a room carries data.routine {id, name, run} (host contract `Entry`): the chat draws the
// routine's name under it. An ordinary message, an older host and an odd stamp draw nothing and keep the message whole.

private func data(_ json: String) throws -> EntryData {
    try JSONDecoder().decode(EntryData.self, from: Data(json.utf8))
}

@Test func aRoutinesAnswerNamesTheRoutine() throws {
    let d = try data(#"{"text":"Three readings","routine":{"id":"reading-list","name":"Reading list","run":"r1"}}"#)
    #expect(d.routine?.id == "reading-list" && d.routine?.run == "r1")
    #expect(d.routine?.shownName == "Reading list")
}

@Test func anOrdinaryMessageNamesNoRoutine() throws {
    #expect(try data(#"{"text":"hi"}"#).routine == nil)
    #expect(try data(#"{"text":"hi","routine":null}"#).routine?.shownName == nil)
}

@Test func anOddStampKeepsTheMessageAndDrawsNothing() throws {
    for odd in [#""reading-list""#, "5", #"{"name":"Reading list"}"#, #"{"id":"a","name":"  "}"#, #"{"id":7,"name":"A"}"#] {
        let d = try data(#"{"text":"still here","routine":"# + odd + "}")
        #expect(d.text == "still here")
        #expect(d.routine?.shownName == nil, "\(odd)")
    }
    #expect(try data(#"{"routine":{"id":"a","name":" Agenda "}}"#).routine?.shownName == "Agenda")
}
