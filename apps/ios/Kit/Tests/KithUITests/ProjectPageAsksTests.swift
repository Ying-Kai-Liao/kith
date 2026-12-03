import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func bot(_ id: String, hq: String? = nil) throws -> Bot {
    let agent = hq.map { #","hqAgent":"\#($0)""# } ?? ""
    let json = #"{"id":"\#(id)","name":"\#(id)","kind":"agent","rev":1,"status":"idle","lastAt":0\#(agent)}"#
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

private func topic(_ id: String, project: String, ask entry: String?) -> WorkTopic {
    WorkTopic(id: id, title: id, project: WorkProject(id: project, name: project), agents: ["x"],
              ask: entry.map { .init(text: "Q?", entryId: $0, chat: "x") }, updatedAt: 1)
}

private func cards(_ asks: [Entry], computer: String = "mac") throws -> [FeedAskCard] {
    FeedAskCards.cards(computers: [FeedAskComputer(id: computer, hostName: "Mac", bots: ["x": try bot("x")], asks: asks)])
}

@Suite struct ProjectAsksTests {
    @Test func theProjectsOpenAsksAreTheQueueCardsOfItsTopics() throws {
        let queue = try cards([permission("p1", chat: "x", at: 1), permission("p2", chat: "x", at: 2), permission("p3", chat: "x", at: 3)])
        let snapshot = WorkSnapshot(computerId: "mac", topics: [
            topic("a", project: "kith", ask: "p2"), topic("b", project: "kith", ask: "p1"), topic("c", project: "other", ask: "p3"),
            topic("d", project: "kith", ask: nil),
        ])
        let items = ProjectAsks.items(projectId: "kith", snapshots: [snapshot], cards: queue)
        // Oldest first, as the queue orders them; another project's ask and a topic with none are left out.
        #expect(items.map(\.card.entry?.id) == ["p1", "p2"])
    }

    @Test func aCardOnAnotherComputerWithTheSameEntryIdIsNotThisProjects() throws {
        let queue = try cards([permission("p1", chat: "x")], computer: "other")
        let snapshot = WorkSnapshot(computerId: "mac", topics: [topic("a", project: "kith", ask: "p1")])
        #expect(ProjectAsks.items(projectId: "kith", snapshots: [snapshot], cards: queue).isEmpty)
    }

    @Test func theBlockCarriesTheCardsOwnAnswersAndTheAgentsTint() throws {
        var card = try #require(try cards([permission("p1", chat: "x")]).first)
        card.color = "kith:coral"
        let block = try #require(ProjectAsks.block(for: card))
        guard case let .choice(choice) = block.body else { Issue.record("not a choice"); return }
        #expect(choice.options.map(\.id) == ["yes", "no"] && block.agent == "kith:coral" && block.answered == nil)
        #expect(ProjectAsks.answered(block, picked: ["yes"], at: 5).answered?.picked == ["yes"])
    }

    @Test func aKeyCardHasNoAnswersToDrawSoItStaysOnTheWorkStrip() throws {
        let key = permission("k", chat: "x") {
            $0.card = "key"
            $0.options = nil
            $0.secret = SecretRequest(service: "github", vars: ["T"])
        }
        let queue = try cards([key])
        let snapshot = WorkSnapshot(computerId: "mac", topics: [topic("a", project: "kith", ask: "k")])
        #expect(ProjectAsks.items(projectId: "kith", snapshots: [snapshot], cards: queue).isEmpty)
    }
}

@Suite @MainActor struct ProjectComposerTests {
    private final class Log { var posts: [(bot: String, text: String, project: String)] = []; var started: [String] = [] }

    private func composer(_ log: Log, owner: String?, chats: [Bot]) -> ProjectComposer {
        ProjectComposer(project: "kith", owner: owner, chats: { chats },
                        startChat: { log.started.append($0); return try bot($0, hq: $0) },
                        post: { bot, text, project, _ in log.posts.append((bot, text, project)) })
    }

    @Test func aMessageGoesToTheKindsAgentWithTheProjectAttached() async throws {
        let log = Log()
        let c = composer(log, owner: "coder", chats: [try bot("chat-coder", hq: "coder"), try bot("chat-mira", hq: "mira")])
        #expect(!c.canSend && c.target == "coder")
        c.edit("  ship it  ")
        await c.send()
        #expect(log.posts.count == 1 && log.posts[0].bot == "chat-coder" && log.posts[0].text == "ship it" && log.posts[0].project == "kith")
        #expect(c.text.isEmpty && c.sent?.agent == "coder")
    }

    @Test func aChipChangesTheAgentAndTappingItAgainGoesBackToTheOwner() async throws {
        let log = Log()
        let c = composer(log, owner: "coder", chats: [try bot("chat-coder", hq: "coder"), try bot("chat-mira", hq: "mira")])
        c.choose("mira")
        #expect(c.target == "mira")
        c.edit("hi")
        await c.send()
        #expect(log.posts.first?.bot == "chat-mira" && c.target == "coder")
        c.choose("mira")
        c.choose("mira")
        #expect(c.target == "coder")
    }

    @Test func noChatYetStartsOneAndAPageWithNoOwnerCannotSend() async throws {
        let log = Log()
        let c = composer(log, owner: "coder", chats: [])
        c.edit("hello")
        await c.send()
        #expect(log.started == ["coder"] && log.posts.count == 1)
        let none = composer(log, owner: nil, chats: [])
        none.edit("hello")
        #expect(!none.canSend)
    }
}
