import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func bot(_ id: String) throws -> Bot {
    let json = #"{"id":"\#(id)","name":"\#(id)","kind":"agent","rev":1,"status":"idle","lastAt":0}"#
    return try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
}

private func ask(_ id: String, chat: String = "x", at: Int64 = 1000, _ configure: (inout EntryData) -> Void = { _ in }) -> Entry {
    var data = EntryData(status: "pending")
    data.title = "git push"
    data.toolKind = "execute"
    data.options = [PermissionOption(optionId: "no", name: "Deny", kind: "reject_once"),
                    PermissionOption(optionId: "yes", name: "Allow once", kind: "allow_once")]
    configure(&data)
    return Entry(id: id, seq: at, botId: chat, rev: 1, kind: "permission", turn: 1, data: data, createdAt: at, updatedAt: at)
}

private func computer(_ id: String = "mac", asks: [Entry], isOwner: Bool = true) throws -> FeedAskComputer {
    FeedAskComputer(id: id, hostName: id, bots: ["x": try bot("x"), "y": try bot("y")], asks: asks, isOwner: isOwner)
}

@Test func theRingCountsOnlyPendingPermissionsOldestFirst() throws {
    let answered = ask("done", at: 500) { $0.status = "answered" }
    let cards = AskQueue.cards(computers: [try computer(asks: [ask("b", at: 2000), ask("a", at: 1000), answered])])
    #expect(cards.map(\.entry?.id) == ["a", "b"])
}

@Test func anAgentsOwnQuestionAndABotFromOutsideStayOutOfTheRing() throws {
    let question = ask("q") {
        $0.toolName = "AskUserQuestion"
        $0.options = [PermissionOption(optionId: "1", name: "One", kind: "allow_once"), PermissionOption(optionId: "2", name: "Two", kind: "allow_once")]
    }
    let cards = AskQueue.cards(computers: [try computer(asks: [question, ask("p")])])
    #expect(cards.map(\.entry?.id) == ["p"])
}

@Test func theRingOfOneAgentCountsItsOwnAsksOnly() throws {
    let cards = AskQueue.cards(computers: [try computer(asks: [ask("a", chat: "x"), ask("b", chat: "y", at: 2000), ask("c", chat: "x", at: 3000)])])
    #expect(AskQueue.cards(cards, chat: "x").map(\.entry?.id) == ["a", "c"])
    #expect(AskQueue.cards(cards, chat: "y").count == 1)
    #expect(AskQueue.cards(cards, chat: "z").isEmpty)
}

@Test func anInviteeSeesOnlyWhatTheHostSaysTheyCanAnswer() throws {
    let owners = ask("owners") { $0.approver = "owner" }
    let mine = ask("mine") { $0.canAnswer = true; $0.approver = "owner" }
    let notMine = ask("not-mine") { $0.canAnswer = false }
    let plain = ask("plain")
    let invited = AskQueue.cards(computers: [try computer(asks: [owners, mine, notMine, plain], isOwner: false)])
    #expect(invited.map(\.entry?.id) == ["mine", "plain"])
    let owner = AskQueue.cards(computers: [try computer(asks: [owners, notMine, plain])])
    #expect(owner.map(\.entry?.id) == ["owners", "plain"])
}

@Test func aChatsOwnPendingEntriesFillInWhereTheHostSendsNoList() throws {
    let listed = ask("a", at: 2000)
    let merged = AskQueue.merged(listed: [listed], chatEntries: [ask("a", at: 2000), ask("b", at: 1000), ask("c") { $0.status = "answered" }], isOwner: true)
    #expect(merged.map(\.id) == ["b", "a"])
    #expect(AskQueue.merged(listed: [], chatEntries: [], isOwner: true).isEmpty)
}

@Test func theStripAndAFoldedCardUseTheAsksOwnWords() throws {
    let key = ask("k", at: 2000) {
        $0.card = "key"
        $0.options = nil
        $0.secret = SecretRequest(service: "cloudflare", vars: ["TOKEN"])
    }
    let cards = AskQueue.cards(computers: [try computer(asks: [ask("a"), key])])
    #expect(AskQueue.headline(1) == "1 ask needs you")
    #expect(AskQueue.headline(3) == "3 asks need you")
    #expect(AskQueue.subtitle(cards) == "git push \u{00B7} Cloudflare")
    #expect(AskQueue.kind(cards[0]).label == "Command")
    #expect(AskQueue.kind(cards[1]).label == "Key")
    #expect(AskQueue.outcome(cards[0], option: "yes") == "Allowed once \u{00B7} git push")
    #expect(AskQueue.outcome(cards[0], option: "no") == "Denied \u{00B7} git push")
    #expect(AskQueue.outcome(cards[0], option: nil) == AskQueue.closedElsewhere)
    #expect(AskQueue.outcome(cards[1], option: "saved") == "Saved \u{00B7} Cloudflare key")
}

@Test func anEscapeCardFoldsToTheHostsShortBarTitle() throws {
    let escape = ask("e", at: 2000) { $0.title = "video asks for your Music folder for Ben's reel"; $0.barTitle = "Music folder for Ben" }
    let cards = AskQueue.cards(computers: [try computer(asks: [escape])])
    #expect(AskQueue.subtitle(cards) == "Music folder for Ben")
    // An older host sends none: the title it has.
    let older = AskQueue.cards(computers: [try computer(asks: [ask("o", at: 2000) { $0.title = "ls -la" }])])
    #expect(AskQueue.subtitle(older) == "ls -la")
}
