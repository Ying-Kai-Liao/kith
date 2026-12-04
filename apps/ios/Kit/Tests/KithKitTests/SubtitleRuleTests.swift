import Testing
@testable import KithKit

@Suite("SubtitleRule candidates")
struct SubtitleRuleTests {
    @Test func sentenceThenClause() {
        #expect(SubtitleRule.candidates("Manage your boards, cards and lists. More.") == ["Manage your boards, cards and lists", "Manage your boards"])
        #expect(SubtitleRule.candidates("Events and invites (and more); free time") == ["Events and invites (and more); free time", "Events and invites"])
        #expect(SubtitleRule.candidates("Plan and track — across teams") == ["Plan and track — across teams", "Plan and track"])
    }

    @Test func clauseNeedsTwoWords() {
        #expect(SubtitleRule.candidates("Repos, issues and pull requests.") == ["Repos, issues and pull requests"])
        #expect(SubtitleRule.candidates("Send, read and organise email. Works with drafts.") == ["Send, read and organise email"])
    }

    @Test func nothingWhenEmpty() {
        #expect(SubtitleRule.candidates(nil).isEmpty)
        #expect(SubtitleRule.candidates("  \n ").isEmpty)
    }

    @Test func abbreviationsAndVersionsDoNotEndTheSentence() {
        #expect(SubtitleRule.candidates("Tools e.g. search and fetch. More.") == ["Tools e.g. search and fetch"])
        #expect(SubtitleRule.candidates("v1.2 of the thing is great. More.") == ["v1.2 of the thing is great"])
    }

    @Test func numbersKeepTheirComma() {
        #expect(SubtitleRule.candidates("Gmail and 1,000 more") == ["Gmail and 1,000 more"])
    }

    @Test func noEllipsisOrTrailingStop() {
        for line in SubtitleRule.candidates("Whole phrase, then more. Next one.") {
            #expect(!line.hasSuffix(".") && !line.contains("…"))
        }
    }
}
