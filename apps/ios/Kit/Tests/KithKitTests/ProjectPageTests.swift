import Foundation
import Testing
@testable import KithKit

// The owner's project page (designer-project-page.md): the host's answer decodes, the app picks one computer's answer,
// and the words and the stale rule it builds itself.

private let unknownFixture = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent() // ProjectPageTests.swift
    .deletingLastPathComponent() // KithKitTests
    .deletingLastPathComponent() // Tests
    .deletingLastPathComponent() // Kit
    .deletingLastPathComponent() // ios
    .deletingLastPathComponent() // apps
    .appending(path: "serve/contract/host/fixtures/unknown/project-page-new-words.json")

private let nowMs: Int64 = 1_764_700_000_000
private let now = Date(timeIntervalSince1970: Double(nowMs) / 1000)

private func page(bound: Bool = true, rev: Int64 = 1, agent: String? = "coder",
                  sections: [HostContract.PageSection] = []) -> HostContract.ProjectPage {
    HostContract.ProjectPage(project: HostContract.WorkProject(id: "kith", name: "Kith"),
                             kind: .init(id: bound ? "kith/release" : "kith/topics", title: bound ? "Release" : "Topics"),
                             bound: bound, rev: rev, agent: agent, sections: sections)
}

private func section(_ id: String, place: Blocks.Place = .page, source: HostContract.SectionSource = .blocks,
                     blocks: [Blocks.Block]? = nil, state: HostContract.SectionState = .filled, empty: String? = nil)
    -> HostContract.PageSection {
    HostContract.PageSection(id: id, title: id, place: place, source: source, blocks: blocks, state: state, empty: empty)
}

private let text = Blocks.Block(id: "b", fallback: "Words", body: .text(Blocks.TextBlock(md: "Words")))

@Suite struct ProjectPageDecodingTests {
    @Test func aNewerHostsPageDecodesAndTheAppSkipsWhatItCannotDraw() throws {
        let raw = try JSONSerialization.jsonObject(with: Data(contentsOf: unknownFixture)) as? [String: Any]
        let body = try JSONSerialization.data(withJSONObject: raw?["body"] ?? [:])
        let decoded = try JSONDecoder().decode(HostContract.ProjectPage.self, from: body)
        #expect(decoded.bound && decoded.rev == 3 && decoded.agent == "coder" && decoded.kind.title == "Release")
        #expect(decoded.sections.count == 4)
        // A place, a source and a state this version doesn't know are their own value, never a failure.
        #expect(decoded.sections[1].place == .unknown && decoded.sections[2].source == .unknown && decoded.sections[3].state == .empty)
        // A block of a type it doesn't know keeps its fallback beside the one it can draw.
        let blocks = try #require(decoded.sections[0].blocks)
        #expect(blocks.count == 2 && blocks[1].fallback == "A block from a newer host")
        if case .unknown = blocks[1].body {} else { Issue.record("the hologram should read as unknown") }
        #expect(ProjectPageRules.drawn(decoded.sections).map(\.id) == ["status"])
    }

    @Test func aWorkAnswerCarriesTheKindAndGlanceOfABoundProject() throws {
        let json = """
        {"sections":[{"project":{"id":"kith","name":"Kith"},"topics":[],
        "kind":{"id":"kith/release","title":"Release"},
        "glance":[{"type":"progress","id":"g","fallback":"14 of 16","label":"Since 0.1.4","done":14,"total":16},{"type":"hologram","id":"h","fallback":"x"}]},
        {"project":{"id":"plain","name":"Plain"},"topics":[]},
        {"project":{"id":"def","name":"Def"},"topics":[],"kind":{"id":"kith/topics","title":"Topics"}}],"rev":1}
        """
        let answer = try JSONDecoder().decode(WorkAnswer.self, from: Data(json.utf8))
        #expect(answer.glances.keys.sorted() == ["kith"])
        #expect(answer.glances["kith"]?.kind.title == "Release" && answer.glances["kith"]?.blocks.count == 2)
    }

    @Test func anOldHostsWorkAnswerHasNoGlances() throws {
        let answer = try JSONDecoder().decode(WorkAnswer.self, from: Data(#"{"sections":[{"topics":[]}],"rev":1}"#.utf8))
        #expect(answer.glances.isEmpty)
    }
}

@Suite struct ProjectPageRouteTests {
    @Test func theBoundAnswerWithTheHighestRevIsThePage() {
        let choice = ProjectPageRules.choose([("a", page(rev: 2)), ("b", page(rev: 5)), ("c", page(bound: false, rev: 9))])
        #expect(choice == .bound("b", page(rev: 5)))
    }

    @Test func theOrderOfComputersBreaksATie() {
        #expect(ProjectPageRules.choose([("a", page(rev: 4)), ("b", page(rev: 4))]) == .bound("a", page(rev: 4)))
    }

    @Test func noBoundAnswerOrNoAnswerIsTodaysPage() {
        #expect(ProjectPageRules.choose([("a", page(bound: false, rev: 0)), ("b", nil)]) == .unbound)
        #expect(ProjectPageRules.choose([]) == .unbound)
    }

    @Test func oneComputerThatCannotSayDoesNotHideAnotherThatBinds() {
        #expect(ProjectPageRules.choose([("a", nil), ("b", page(rev: 1))]) == .bound("b", page(rev: 1)))
    }
}

@Suite struct ProjectPageSectionRuleTests {
    @Test func theGlanceAndWhatTheAppCannotPlaceAreNotDrawn() {
        let drawn = ProjectPageRules.drawn([
            section("a", blocks: [text]), section("g", place: .glance, blocks: [text]), section("u", place: .unknown, blocks: [text]),
            section("h", source: .unknown, blocks: [text]), section("k", place: .ask, blocks: [text]),
        ])
        #expect(drawn.map(\.id) == ["a"])
    }

    @Test func anEmptySectionShowsItsSentenceOrIsLeftOut() {
        let drawn = ProjectPageRules.drawn([
            section("said", state: .empty, empty: "Nothing released yet."), section("mute", state: .empty),
            section("none", blocks: [], empty: "Nothing."), section("full", blocks: [text], empty: "Never shown."),
        ])
        #expect(drawn.map(\.id) == ["said", "none", "full"])
        #expect(ProjectPageRules.emptyWords(drawn[0]) == "Nothing released yet.")
        #expect(ProjectPageRules.emptyWords(drawn[1]) == "Nothing.")
        #expect(ProjectPageRules.emptyWords(drawn[2]) == nil)
    }
}

@Suite struct ProjectPageFreshnessTests {
    private let hour: Int64 = 3_600_000

    @Test func staleOnlyPastFreshFor() {
        #expect(!ProjectPageRules.isStale(at: nowMs - hour / 2, freshFor: hour, now: now))
        #expect(ProjectPageRules.isStale(at: nowMs - 2 * hour, freshFor: hour, now: now))
    }

    @Test func aSectionWithNoAtOrNoFreshForIsNeverStale() {
        #expect(!ProjectPageRules.isStale(at: nil, freshFor: hour, now: now, offline: true))
        #expect(!ProjectPageRules.isStale(at: nowMs - 99 * hour, freshFor: nil, now: now))
    }

    @Test func aHeldAnswerShowsWhenEverySectionWasFilled() {
        #expect(ProjectPageRules.isStale(at: nowMs - 60_000, freshFor: hour, now: now, offline: true))
    }

    @Test func timesReadAsClockYesterdayWeekdayAndDate() {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "UTC")!
        let locale = Locale(identifier: "en_US")
        func word(_ ago: Int64) -> String { ProjectPageRules.timeWord(nowMs - ago, now: now, calendar: cal, locale: locale) }
        let day: Int64 = 86_400_000
        #expect(!word(60_000).contains("Yesterday") && word(60_000).contains(":"))
        #expect(word(day).hasPrefix("Yesterday "))
        #expect(!word(3 * day).hasPrefix("Yesterday") && word(3 * day).contains(":"))
        #expect(!word(10 * day).contains(":"))
    }

    @Test func agoWords() {
        #expect(ProjectPageRules.agoWord(nowMs - 2 * hour, now: now) == "2h ago")
        #expect(ProjectPageRules.agoWord(nowMs - 3 * 86_400_000, now: now) == "3d ago")
        #expect(ProjectPageRules.agoWord(nowMs - 5_000, now: now) == "just now")
    }
}

@Suite struct ProjectPageWordsTests {
    @Test func theFooterIsBuiltFromTheAnswer() {
        #expect(ProjectPageRules.footer(kind: "Release", agent: "coder", when: "after each merge")
            == "Release template \u{00B7} coder fills it after each merge")
        #expect(ProjectPageRules.footer(kind: "Release", agent: "coder", when: nil) == "Release template \u{00B7} coder fills it")
        #expect(ProjectPageRules.footer(kind: "Release", agent: nil, when: "x") == "Release template")
    }

    @Test func theBarReadsAloud() {
        #expect(ProjectPageRules.spoken(project: "Kith", kind: "Release", members: ["coder", "architect", "devops"])
            == "Kith, Release, with coder, architect and devops")
        #expect(ProjectPageRules.spoken(project: "Kith", kind: "Release", members: []) == "Kith, Release")
    }

    @Test func theFacesAreTheOwnerThenTheNewestTopicsAgentsAtMostThree() {
        func entry(_ id: String, _ agents: [String], _ at: Int64) -> WorkEntry {
            WorkEntry(computerId: "m", topic: WorkTopic(id: id, title: id, agents: agents, updatedAt: at))
        }
        let topics = [entry("old", ["juno"], 1), entry("new", ["otto", "mira"], 9), entry("mid", ["coder", "otto"], 5)]
        #expect(ProjectPageRules.members(owner: "coder", topics: topics) == ["coder", "mira", "otto"])
        #expect(ProjectPageRules.members(owner: nil, topics: topics) == ["mira", "otto", "coder"])
    }
}

@Suite @MainActor struct ProjectPageStoreTests {
    private final class Host: WorkHost, @unchecked Sendable {
        var pages: [HostContract.ProjectPage] = []
        var error: Error?
        var calls = 0
        func workItems(project: String?, agent: String?) async throws -> WorkAnswer { WorkAnswer() }
        func projectPage(project: String) async throws -> HostContract.ProjectPage {
            calls += 1
            if let error { throw error }
            return pages[min(calls, pages.count) - 1]
        }
    }

    @Test func aReadIsKeptAndAnOlderOneNeverReplacesIt() async {
        let host = Host()
        host.pages = [page(rev: 5), page(rev: 3)]
        let store = WorkStore(host: { host })
        _ = await store.loadPage("kith")
        let again = await store.loadPage("kith")
        #expect(again == .answered(page(rev: 5)) && store.pages["kith"]?.rev == 5)
    }

    @Test func aHostWithoutTheMethodIsUnsupportedNotAnError() async {
        let host = Host()
        host.error = HostError.http(404, "unknown method")
        #expect(await WorkStore(host: { host }).loadPage("kith") == .unsupported)
    }

    @Test func aFailedReadKeepsTheLastAnswerToDraw() async {
        let host = Host()
        host.pages = [page(rev: 2)]
        let store = WorkStore(host: { host })
        _ = await store.loadPage("kith")
        host.error = NSError(domain: "t", code: 1, userInfo: [NSLocalizedDescriptionKey: "timed out"])
        #expect(await store.loadPage("kith") == .failed(cached: page(rev: 2)))
        #expect(await WorkStore(host: { nil }).loadPage("kith") == .failed(cached: nil))
    }

    @Test func aHostDoubleThatPredatesPagesIsAnOldHost() async {
        final class Old: WorkHost, @unchecked Sendable {
            func workItems(project: String?, agent: String?) async throws -> WorkAnswer { WorkAnswer() }
        }
        let old = Old()
        #expect(await WorkStore(host: { old }).loadPage("kith") == .unsupported)
    }

    @Test func workKeepsTheGlanceOfABoundProjectFromTheSameRead() {
        let store = WorkStore(host: { nil })
        let glance = Blocks.Block(id: "g", fallback: "14 of 16", body: .progress(Blocks.ProgressBlock(label: "Since 0.1.4", done: 14, total: 16)))
        store.apply(WorkAnswer(sections: [.init(project: WorkProject(id: "kith", name: "Kith"), topics: [],
                                                kind: .init(id: "kith/release", title: "Release"), glance: [glance])], rev: 2))
        let sections = WorkBoard.home([WorkSnapshot(computerId: "m", topics: [], glances: store.glances)])
        #expect(store.glances["kith"]?.kind.title == "Release")
        // A newer read that no longer binds it drops the glance.
        store.apply(WorkAnswer(sections: [], rev: 3))
        #expect(store.glances.isEmpty && sections.isEmpty)
    }
}

@Suite struct WorkBoardBoundTests {
    private func entry(_ n: Int, project: String = "kith", ask: Bool = false) -> WorkTopic {
        WorkTopic(id: "t\(n)", title: "t\(n)", project: WorkProject(id: project, name: project), agents: ["coder"],
                  ask: ask ? .init(text: "Q?", entryId: "e\(n)", chat: "coder") : nil, updatedAt: Int64(n))
    }

    @Test func aBoundProjectShowsThreeRowsAndAnUnboundOneSix() {
        let topics = (1...8).map { entry($0) } + (1...8).map { WorkTopic(id: "u\($0)", title: "u", project: WorkProject(id: "plain", name: "plain"), updatedAt: Int64($0)) }
        let glance = ProjectGlance(kind: .init(id: "kith/release", title: "Release"))
        let sections = WorkBoard.home([WorkSnapshot(computerId: "m", topics: topics, glances: ["kith": glance])])
        let bound = sections.first { $0.projectId == "kith" }!, plain = sections.first { $0.projectId == "plain" }!
        #expect(bound.kind?.title == "Release" && bound.shownEntries.count == 3 && bound.total == 8)
        #expect(plain.kind == nil && plain.shownEntries.count == 6)
    }

    @Test func theProjectPagesTopicsAreSixAcrossComputersAskFirst() {
        let a = WorkSnapshot(computerId: "a", topics: (1...5).map { entry($0) })
        let b = WorkSnapshot(computerId: "b", topics: [entry(0, ask: true)] + (6...9).map { entry($0) })
        let topics = WorkBoard.projectTopics("kith", [a, b])
        #expect(topics.total == 10 && topics.entries.count == 6)
        #expect(topics.entries.first?.topic.id == "t0" && topics.entries.dropFirst().first?.topic.id == "t9")
    }
}
