import Foundation
import Testing
@testable import KithKit
@testable import KithUI

private func at(_ hour: Int, _ minute: Int = 0, day: Int = 8) -> Date {
    Calendar.current.date(from: DateComponents(year: 2026, month: 12, day: day, hour: hour, minute: minute))!
}

private let now = at(9)

private func fu(_ id: String = "f1", state: KithFollowUp.State = .coming, at date: Date = at(15), entry: String? = "e1",
                quote: String? = "Look again at 3 pm", endedAt: Date? = nil, reply: KithFollowUp.Reply? = nil) -> KithFollowUp {
    KithFollowUp(id: id, state: state, reason: "check the backup", at: date,
                 source: entry.map { KithFollowUp.Source(chat: "b", entry: $0) }, quote: quote, endedAt: endedAt, reply: reply)
}

private func entry(_ id: String, mark: EntryFollowUpMark? = nil) -> Entry {
    var data = EntryData(status: "done")
    data.followUp = mark
    return Entry(id: id, seq: 1, botId: "b", rev: 1, kind: "agent", turn: 1, data: data, createdAt: 1, updatedAt: 1)
}

@Test func aComingFollowUpReadsTodayTomorrowOrTheDate() {
    #expect(FollowUpLookup.chipText(fu(), now: now) == "today 15:00")
    #expect(FollowUpLookup.chipText(fu(at: at(7, 5, day: 9)), now: now) == "tomorrow 07:05")
    #expect(FollowUpLookup.chipText(fu(at: at(7, 5, day: 12)), now: now).hasSuffix(" 07:05"))
}

@Test func anEndedFollowUpReadsDoneNotNeededOrCancelled() {
    #expect(FollowUpLookup.chipText(fu(state: .fired, endedAt: at(15, 2)), now: now) == "done 15:02")
    #expect(FollowUpLookup.chipText(fu(state: .expired), now: now) == "not needed")
    #expect(FollowUpLookup.chipText(fu(state: .cancelled), now: now) == "cancelled")
}

@Test func chipsGoUnderTheSourceEntryAndStackInTimeOrder() {
    let lookup = FollowUpLookup(followUps: [fu("b", at: at(16)), fu("a"), fu("c", entry: nil), fu("d", entry: "e2")])
    #expect(lookup.chips(for: "e1").map(\.id) == ["a", "b"])
    #expect(lookup.chips(for: "e2").map(\.id) == ["d"])
    #expect(lookup.chips(for: "unloaded").isEmpty)
    #expect(FollowUpLookup().chips(for: "e1").isEmpty)
}

@Test func endedTodayRowsKeepTheirChipFromTheInfo() throws {
    let json = #"{"agent":"ada","schedules":[{"id":"fu-1","task":"t","followUp":{"id":"a","jobId":"fu-1","at":1000,"source":{"chat":"b","entry":"e1"}}}],"followUpsEnded":[{"id":"z","state":"fired","at":1,"endedAt":2000,"source":{"chat":"b","entry":"e1"},"reply":{"chat":"b","entry":"r1"}}]}"#
    let info = try JSONDecoder().decode(KithInfo.self, from: Data(json.utf8))
    let lookup = FollowUpLookup(info: info)
    #expect(lookup.chips(for: "e1").map(\.id) == ["z", "a"])
}

@Test func theReplyIsFoundByItsMarkElseByTheListing() {
    let a = fu("a", state: .fired, reply: .init(chat: "b", entry: "r1"))
    let b = fu("b", state: .fired, reply: .init(chat: "b", entry: "r2"))
    let lookup = FollowUpLookup(followUps: [a, b])
    #expect(lookup.answered(by: entry("r2", mark: EntryFollowUpMark(id: "a")))?.id == "a")
    #expect(lookup.answered(by: entry("r2"))?.id == "b")
    #expect(lookup.answered(by: entry("other")) == nil)
}

@Test func theReplyLineQuotesTheMarkThenTheOwnerThenTheReason() {
    #expect(FollowUpLookup.lineText(fu(), mark: nil) == "Look again at 3 pm")
    #expect(FollowUpLookup.lineText(fu(quote: nil), mark: nil) == "check the backup")
    #expect(FollowUpLookup.lineText(fu(), mark: EntryFollowUpMark(id: "f1", quote: "from the mark")) == "from the mark")
}

@Test func aTapOpensTheMenuWhileComingAndTheReplyOnceDone() {
    #expect(FollowUpLookup.tap(fu()) == .menu)
    #expect(FollowUpLookup.tap(fu(state: .fired, reply: .init(chat: "b", entry: "r"))) == .reply)
    #expect(FollowUpLookup.tap(fu(state: .fired)) == nil)
    #expect(FollowUpLookup.tap(fu(state: .cancelled)) == nil)
}

@Test func anOldHostWithoutTheFieldsMakesNoChips() throws {
    let info = try JSONDecoder().decode(KithInfo.self, from: Data(#"{"agent":"ada"}"#.utf8))
    #expect(FollowUpLookup(info: info).all.isEmpty)
}
