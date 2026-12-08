import Foundation
import Testing

@testable import KithKit

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

private let coming = #"{"id":"f1","jobId":"fu-1","state":"coming","setBy":"agent","reason":"check the backup","at":1764500000000,"source":{"chat":"b1","thread":null,"entry":"e9"},"ownerRequested":false,"urgent":false,"topic":null,"expiresAt":1764507200000,"quote":"I'll look again at 3 pm."}"#

@Test func jobRowCarriesFollowUpAndOldHostsDoNot() throws {
    let job = try decode(KithSchedule.self, #"{"id":"fu-1","task":"t","followUp":\#(coming)}"#)
    #expect(job.followUp?.reason == "check the backup" && job.followUp?.state == .coming)
    #expect(job.followUp?.source?.entry == "e9" && job.followUp?.source?.thread == nil)
    #expect(job.followUp?.at == Date(timeIntervalSince1970: 1_764_500_000))
    let plain = try decode(KithSchedule.self, #"{"id":"morning","task":"t"}"#)
    #expect(plain.followUp == nil)
    let info = try decode(KithInfo.self, #"{"agent":"ada"}"#)
    #expect(info.followUpsEnded.isEmpty)
}

@Test func endedFollowUpsDecodeWithTheirReplyAndNotifyAndOneBadEntryDropsAlone() throws {
    let ended = #"{"id":"f2","jobId":"fu-2","state":"fired","reason":"post the result","at":1764400000000,"endedAt":1764400060000,"endedWhy":"posted","reply":{"chat":"b1","entry":"r1"},"notify":{"kind":"silent","countToday":4},"agent":"ada","botId":"b1"}"#
    let listing = try decode(KithScheduleListing.self, #"{"schedules":[],"followUpsEnded":[\#(ended),{"nope":1}]}"#)
    #expect(listing.followUpsEnded.count == 1)
    let fu = listing.followUpsEnded[0]
    #expect(fu.state == .fired && fu.reply?.entry == "r1" && fu.notify?.kind == .silent && fu.notify?.countToday == 4)
    #expect(fu.botId == "b1" && fu.isEnded)
    let unknown = try decode(KithFollowUp.self, #"{"id":"f3","state":"weird","notify":{"kind":"mystery"}}"#)
    #expect(unknown.state == .coming && unknown.notify == nil)
}

@Test func groupingSplitsComingFromEarlierTodayAndHidesFollowUpsFromPlainRoutines() throws {
    let later = try decode(KithSchedule.self, #"{"id":"fu-1","task":"t","botId":"b1","followUp":{"id":"a","jobId":"fu-1","at":2000}}"#)
    let sooner = try decode(KithSchedule.self, #"{"id":"fu-2","task":"t","botId":"b1","followUp":{"id":"b","jobId":"fu-2","at":1000}}"#)
    let other = try decode(KithSchedule.self, #"{"id":"fu-3","task":"t","botId":"b2","followUp":{"id":"c","jobId":"fu-3","at":500}}"#)
    let plain = try decode(KithSchedule.self, #"{"id":"morning","task":"t","botId":"b1"}"#)
    let old = try decode(KithFollowUp.self, #"{"id":"d","state":"expired","at":1,"endedAt":10,"botId":"b1"}"#)
    let newer = try decode(KithFollowUp.self, #"{"id":"e","state":"cancelled","at":1,"endedAt":20,"botId":"b1"}"#)
    let elsewhere = try decode(KithFollowUp.self, #"{"id":"g","state":"fired","at":1,"endedAt":30,"botId":"b2"}"#)
    let jobs = [later, sooner, other, plain]
    let all = KithFollowUps.group(jobs: jobs, ended: [old, newer, elsewhere])
    #expect(all.coming.map(\.id) == ["c", "b", "a"] && all.earlier.map(\.id) == ["g", "e", "d"])
    let mine = KithFollowUps.group(jobs: jobs, ended: [old, newer, elsewhere], botId: "b1")
    #expect(mine.coming.map(\.id) == ["b", "a"] && mine.earlier.map(\.id) == ["e", "d"])
    #expect(KithFollowUps.plain(jobs).map(\.id) == ["morning"])
    #expect(KithFollowUps.group(jobs: [plain], ended: []).isEmpty)
}

private let utc: Calendar = {
    var c = Calendar(identifier: .gregorian)
    c.timeZone = TimeZone(identifier: "UTC")!
    return c
}()

private func date(_ day: Int, _ hour: Int, _ minute: Int) -> Date {
    utc.date(from: DateComponents(year: 2026, month: 12, day: day, hour: hour, minute: minute))!
}

private func followUp(_ json: String) throws -> KithFollowUp {
    try decode(KithFollowUp.self, #"{"id":"f","reason":"check the backup","at":1000"# + json + "}")
}

@Test func theTileSaysTheDayOverTheTime() throws {
    let now = date(8, 9, 0)
    func tile(_ at: Date) -> (day: String, time: String) { KithFollowUp(id: "a", reason: "r", at: at).tile(now: now, calendar: utc) }
    #expect(tile(date(8, 15, 0)) == ("TODAY", "15:00"))
    #expect(tile(date(9, 3, 45)) == ("WED", "3:45"))
    #expect(tile(date(20, 8, 0)) == ("20 DEC", "8:00"))
}

@Test func eachStateSaysItsLine() throws {
    let asked = try followUp(#","ownerRequested":true,"quote":"Remind me the night before""#)
    #expect(asked.stateLine(calendar: utc) == "You: “Remind me the night before”")
    #expect(try followUp(#","quote":"I’ll look again at 3 pm.""#).stateLine(calendar: utc) == "“I’ll look again at 3 pm.”")
    let held = KithFollowUp(id: "h", reason: "r", at: date(8, 22, 30), notify: .init(kind: .held, until: date(9, 7, 0)))
    #expect(held.isHeld && held.stateLine(calendar: utc) == "Quiet hours · set for 7:00" && held.tile(now: date(8, 9, 0), calendar: utc).time == "7:00")
    let fired = KithFollowUp(id: "x", state: .fired, reason: "r", at: date(8, 9, 0), endedAt: date(8, 9, 2), endedWhy: "all green")
    #expect(fired.stateLine(calendar: utc) == "Posted 9:02 · all green")
    let silent = KithFollowUp(id: "s", state: .fired, reason: "r", at: date(8, 9, 0), endedAt: date(8, 9, 2), notify: .init(kind: .silent, countToday: 4))
    #expect(silent.stateLine(calendar: utc) == "Posted without sound · 4 today already")
    let expired = KithFollowUp(id: "e", state: .expired, reason: "r", at: date(8, 9, 0), endedWhy: "Sarah replied 10:41")
    #expect(expired.stateLine(calendar: utc) == "Not needed · Sarah replied 10:41")
    let byYou = KithFollowUp(id: "c", state: .cancelled, reason: "r", at: date(8, 9, 0), endedAt: date(8, 10, 12), endedWhy: "cancelled by Kai", agent: "personal")
    #expect(byYou.stateLine(calendar: utc) == "Cancelled by you 10:12")
    let byAgent = KithFollowUp(id: "d", state: .cancelled, reason: "r", at: date(8, 9, 0), endedWhy: "cancelled by personal: trip moved", agent: "personal")
    #expect(byAgent.stateLine(calendar: utc) == "Cancelled by personal · trip moved")
}
