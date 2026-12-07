import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func bot(_ id: String, name: String? = nil) throws -> Bot {
    let json = #"{"id":"\#(id)","name":"\#(name ?? id)","kind":"agent","rev":1,"status":"idle","lastAt":0}"#
    return try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
}

private func permission(_ id: String, chat: String, at: Int64 = 1000, _ configure: (inout EntryData) -> Void = { _ in }) -> Entry {
    var data = EntryData(status: "pending")
    data.title = "swift test"
    data.toolKind = "execute"
    data.options = [PermissionOption(optionId: "no", name: "Deny", kind: "reject_once"),
                    PermissionOption(optionId: "yes", name: "Allow once", kind: "allow_once")]
    configure(&data)
    return Entry(id: id, seq: at, botId: chat, rev: 1, kind: "permission", turn: 1, data: data, createdAt: at, updatedAt: at)
}

private func keyCard(_ id: String, chat: String, agent: String? = nil) -> Entry {
    permission(id, chat: chat) {
        $0.card = "key"
        $0.options = nil
        $0.agent = agent
        $0.secret = SecretRequest(service: "github", vars: ["GITHUB_TOKEN"])
    }
}

private func computer(_ id: String = "mac", bots: [Bot] = [], asks: [Entry]) -> FeedAskComputer {
    FeedAskComputer(id: id, hostName: "Mac \(id)", bots: Dictionary(uniqueKeysWithValues: bots.map { ($0.id, $0) }), asks: asks)
}

@Test func asksOfEveryComputerAreMergedOldestFirst() throws {
    let a = computer("a", bots: [try bot("x")], asks: [permission("p2", chat: "x", at: 2000)])
    let b = computer("b", bots: [try bot("y")], asks: [permission("p1", chat: "y", at: 1000)])
    let cards = FeedAskCards.cards(computers: [a, b])
    #expect(cards.map(\.entry?.id) == ["p1", "p2"])
    #expect(cards.map(\.computerId) == ["b", "a"])
}

@Test func theCardOffersOnlyItsOwnAnswersAndAPlainNoReadsNotNow() throws {
    let cards = FeedAskCards.cards(computers: [computer(bots: [try bot("x", name: "Coder")], asks: [permission("p", chat: "x")])])
    let card = try #require(cards.first)
    #expect(card.card.heading == "Coder")
    #expect(card.card.question == "Wants to run a command")
    #expect(card.card.detail == "swift test")
    #expect(card.card.options.map(\.id) == ["yes", "no"])
    #expect(card.card.options.map(\.title) == ["Allow", "Not now"])
    #expect(card.more.isEmpty)
}

@Test func moreThanTwoAnswersShowTheAllowAndTheNoAndKeepTheRestOneTapAway() throws {
    let entry = permission("p", chat: "x") {
        $0.options = [PermissionOption(optionId: "always", name: "Always", kind: "allow_always"),
                      PermissionOption(optionId: "yes", name: "Once", kind: "allow_once"),
                      PermissionOption(optionId: "session", name: "This session", kind: "allow_always"),
                      PermissionOption(optionId: "no", name: "No", kind: "reject_once")]
    }
    let card = try #require(FeedAskCards.cards(computers: [computer(bots: [try bot("x")], asks: [entry])]).first)
    #expect(card.inline.options.map(\.id) == ["yes", "no"])
    #expect(Set(card.more.map(\.id)) == ["always", "session"])
}

@Test func anEdgeCardKeepsTheHostsWords() throws {
    let entry = permission("p", chat: "x") {
        $0.edge = PermissionEdge(kind: "door")
        $0.options = [PermissionOption(optionId: "no", name: "Keep it closed", kind: "reject_once")]
    }
    let card = try #require(FeedAskCards.cards(computers: [computer(bots: [try bot("x")], asks: [entry])]).first)
    #expect(card.card.options.map(\.title) == ["Keep it closed"])
}

@Test func anInviteesCardNamesThePersonAndTheAgent() throws {
    let entry = permission("p", chat: "invitee-chat") { $0.personName = "Lee"; $0.agent = "house"; $0.approver = "owner" }
    let card = try #require(FeedAskCards.cards(computers: [computer(asks: [entry])]).first)
    #expect(card.card.heading == "Lee · house")
}

@Test func aRoomsPersonTurnNamesTheRoom() throws {
    let entry = permission("p", chat: "x") { $0.personName = "everyone in Studio" }
    let card = try #require(FeedAskCards.cards(computers: [computer(bots: [try bot("x", name: "Ada")], asks: [entry])]).first)
    #expect(card.card.heading == "everyone in Studio · Ada")
}

@Test func aSecretCardIsARowWithNoOptionsThatOpensItsChat() throws {
    let card = try #require(FeedAskCards.cards(computers: [computer(bots: [try bot("x", name: "Ada")], asks: [keyCard("k1", chat: "x")])]).first)
    #expect(card.opensChat)
    #expect(card.card.question == "Ada needs a key for github")
    #expect(card.card.options.isEmpty && card.more.isEmpty)
    #expect(card.chat == "x")
}

@Test func aSecretCardInACardLaneNamesTheAgentAndOpensTheLane() throws {
    let card = try #require(FeedAskCards.cards(computers: [computer(asks: [keyCard("k1", chat: "cards:house", agent: "house")])]).first)
    #expect(card.card.question == "house needs a key for github")
    #expect(card.chat == "cards:house")
}

@Test func botsFromOutsideComeFirst() throws {
    let request = BotGuest(botId: "bg", name: "Rex", state: .pending, agents: ["house"], createdAt: 5000)
    let mac = FeedAskComputer(id: "mac", hostName: "Mac", bots: [:], asks: [permission("p", chat: "x", at: 1)], botRequests: [request])
    let cards = FeedAskCards.cards(computers: [mac])
    #expect(cards.map(\.id) == ["mac/bot/bg", "mac/p"])
    #expect(cards.first?.entry == nil)
}

@Test func aRowCountsOnlyPendingCardsWaitingOnThisAccount() {
    let entries = [permission("a", chat: "x"), permission("b", chat: "x") { $0.approver = "member" },
                   permission("c", chat: "x") { $0.approver = "owner" }, permission("d", chat: "x") { $0.status = "answered" }]
    #expect(FeedAskCards.waitingCount(in: entries) == 2)
    #expect(FeedAskCards.waitingCount(in: []) == 0)
}

@Test func anAgentsQuestionShowsItsOwnAnswersAndAPermissionKeepsItsCard() throws {
    let question = permission("q", chat: "demo") {
        $0.toolName = "AskUserQuestion"
        $0.agent = "video"
        $0.title = "Subtitles: Chinese only, or Chinese and English?"
        $0.options = [PermissionOption(optionId: "zh", name: "中文", kind: "allow_once"),
                      PermissionOption(optionId: "both", name: "中文 + English", kind: "reject_once")]
    }
    let cards = FeedAskCards.cards(computers: [computer(bots: [try bot("video", name: "Video")], asks: [question, permission("p", chat: "x", at: 2000)])])
    let asked = try #require(cards.first { $0.entry?.id == "q" }?.question)
    #expect(asked.agent == "Video")
    #expect(asked.title == "Subtitles: Chinese only, or Chinese and English?")
    #expect(asked.options.map(\.title) == ["中文", "中文 + English"])
    #expect(asked.options.map(\.role) == [.primary, .normal])
    #expect(cards.first { $0.entry?.id == "p" }?.question == nil)
}

@Test func aQuestionNeedsTheToolNameAndItsOwnOptions() {
    // An older host sends no tool name; a question with one option has nothing to choose between.
    #expect(!FeedAskCards.isQuestion(permission("a", chat: "x")))
    #expect(!FeedAskCards.isQuestion(permission("b", chat: "x") { $0.toolName = "AskUserQuestion"; $0.options = [PermissionOption(optionId: "y", name: "Yes", kind: "allow_once")] }))
    #expect(FeedAskCards.isQuestion(permission("c", chat: "x") { $0.toolName = "AskUserQuestion"; $0.options = [PermissionOption(optionId: "y", name: "Yes", kind: "allow_once"), PermissionOption(optionId: "n", name: "No", kind: "reject_once")] }))
    #expect(!FeedAskCards.isQuestion(permission("d", chat: "x") { $0.toolName = "Bash" }))
}

@MainActor @Test func anEscapeCardHeadsWithTheBarTitleAndReadsAsASentence() throws {
    func model(barTitle: String?) throws -> DecisionCardModel {
        let entry = permission("e", chat: "video") {
            $0.title = "video asks for your Music folder for Ben's reel"; $0.agent = "video"; $0.barTitle = barTitle
            $0.options = [PermissionOption(optionId: "task", name: "For this task", kind: "allow_once"),
                          PermissionOption(optionId: "deny", name: "Not now", kind: "reject_once")]
        }
        return PermissionCard(entry: entry, hostName: "Studio Mac", agent: try bot("video", name: "Video"), respond: { _ in }).cardModel
    }
    let escape = try model(barTitle: "Music folder for Ben")
    #expect(escape.question == "Music folder for Ben")
    #expect(escape.detail == "Video asks for your Music folder for Ben's reel")
    #expect(escape.detailIsProse)
    #expect(escape.heading == "Runs on Studio Mac")
    // An older host sends no barTitle: today's card.
    let older = try model(barTitle: nil)
    #expect(older.question == "Wants to run a command")
    #expect(!older.detailIsProse)
}
