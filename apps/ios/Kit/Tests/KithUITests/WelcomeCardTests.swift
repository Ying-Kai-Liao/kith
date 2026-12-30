import Foundation
import Testing
@testable import KithKit
@testable import KithUI

@Test func startersShowUntilTheFirstOwnMessage() {
    let starters = ["What can you do?", "Show me an example"]
    #expect(WelcomeLogic.showsStarters(starters, sent: false))
    #expect(!WelcomeLogic.showsStarters(starters, sent: true))
}

@Test func noStartersMeansNoChipRow() {
    #expect(!WelcomeLogic.showsStarters([], sent: false))
    #expect(!WelcomeLogic.showsStarters(["  ", ""], sent: false))
}

@Test func firstMessageIsRememberedPerChat() throws {
    let defaults = try #require(UserDefaults(suiteName: "welcome-tests-\(UUID().uuidString)"))
    #expect(!WelcomeLogic.hasSent("designer", defaults: defaults))
    WelcomeLogic.markSent("designer", defaults: defaults)
    #expect(WelcomeLogic.hasSent("designer", defaults: defaults))
    #expect(!WelcomeLogic.hasSent("video", defaults: defaults))
}

@Test func headerNamesWhatWasShared() {
    func item(_ name: String) -> HostContract.WelcomeItem { .init(kind: .agent, id: name, name: name, level: .ask, line: "") }
    #expect(WelcomeLogic.header(owner: "Kai", items: [item("Ada")]) == "Kai shared Ada with you")
    #expect(WelcomeLogic.header(owner: nil, items: [item("Ada")]) == "The owner shared Ada with you")
    #expect(WelcomeLogic.header(owner: "Kai", items: [item("Ada"), item("Remy"), item("Crew")]) == "Kai shared Ada, Remy and Crew with you")
}

@Test func levelLinesFollowTheDesign() {
    #expect(WelcomeLogic.tag(.ask) == "Can ask")
    #expect(WelcomeLogic.meaning(.ask, owner: "Kai") == "Answers questions, changes nothing")
    #expect(WelcomeLogic.meaning(.work, owner: "Kai") == "Makes things for you, on Kai's Mac")
    #expect(WelcomeLogic.body(.ask, owner: "Kai") == "Answers questions here and changes nothing. Asking it to make something asks Kai.")
    #expect(WelcomeLogic.body(.work, owner: "Kai") == "It runs on Kai's Mac; Kai is asked first for anything new.")
}
