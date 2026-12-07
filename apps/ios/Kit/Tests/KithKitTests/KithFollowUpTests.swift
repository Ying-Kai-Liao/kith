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
