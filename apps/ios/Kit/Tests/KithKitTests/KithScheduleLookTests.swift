import Foundation
import Testing

@testable import KithKit

private let utc = TimeZone(identifier: "UTC")!
private let now = Date(timeIntervalSince1970: 1_765_000_000)

private func job(_ extra: String = "") throws -> KithSchedule {
    let json = #"{"id":"j","task":"t"\#(extra.isEmpty ? "" : "," + extra)}"#
    return try JSONDecoder().decode(KithSchedule.self, from: Data(json.utf8))
}

@Test func cronTilesShowTheTimeOverTheDays() throws {
    #expect(try job(#""cron":"0 7 * * *""#).tile() == ScheduleTile(big: "7:00", top: ""))
    #expect(try job(#""cron":"30 12 * * 1-5""#).tile() == ScheduleTile(big: "12:30", top: "M–F"))
    #expect(try job(#""cron":"0 19 * * 0""#).tile() == ScheduleTile(big: "19:00", top: "sun"))
    #expect(try job(#""cron":"0 9 1 * *""#).tile() == ScheduleTile(big: "9:00", top: "1st"))
    #expect(try job(#""cron":"0 */2 * * *""#).tile() == ScheduleTile(big: "2 h", top: "every"))
    #expect(try job(#""cron":"*/15 * * * *""#).tile() == ScheduleTile(big: "15 m", top: "every"))
}

@Test func aScheduleWithNoShortFormHasNoTileAndKeepsItsFullWords() throws {
    let odd = try job(#""cron":"5 * * * *""#)
    #expect(odd.tile() == nil)
    #expect(odd.cadence() == "Every hour at :05")
    let custom = try job(#""cron":"0 9 1-7 6 *""#)
    #expect(custom.tile() == nil)
    #expect(custom.cadence() == ScheduleWords.custom)
}

@Test func intervalsAndOnceHaveTiles() throws {
    let every = try job(#""trigger":{"type":"interval","every":7200}"#)
    #expect(every.tile() == ScheduleTile(big: "2 h", top: "every"))
    #expect(every.cadence() == "Every 2 hours")
    let at = Int64(now.timeIntervalSince1970 * 1000) + 2 * 86_400_000
    let once = try job(#""trigger":{"type":"once","at":\#(at)}"#)
    #expect(once.tile(now: now, timeZone: utc)?.top.count == 3)
    #expect(once.cadence(now: now, timeZone: utc).hasPrefix("Once · "))
}

@Test func eventsAndLinksHaveNoTileAndSayWhatStartsThem() throws {
    let link = try job(#""trigger":{"type":"webhook"}"#)
    #expect(link.tile() == nil)
    #expect(link.cadence() == "Its link is called")
    #expect(try job(#""trigger":{"type":"event"}"#).cadence() == "An event happens")
}

@Test func cadenceDropsTheTimeTheTileShows() throws {
    #expect(try job(#""cron":"0 7 * * *""#).cadence() == "Every day")
    #expect(try job(#""cron":"30 12 * * 1-5""#).cadence() == "Weekdays")
    #expect(try job(#""cron":"0 19 * * 0""#).cadence() == "Sundays")
}

@Test func rowLinesNameTheLastRunAndOneThingAtTheEnd() throws {
    let hour = 3_600_000.0
    let ms = now.timeIntervalSince1970 * 1000
    let done = try job(#""cron":"0 7 * * *","last_run":\#(Int64(ms - 3 * hour)),"last_status":"done""#).rowLine(now: now, timeZone: utc)
    #expect(done.text == "Every day · done 3 h ago")
    #expect(done.end == .chevron && !done.warning)

    let running = try job(#""cron":"0 7 * * *","last_status":"running""#).rowLine(now: now, timeZone: utc)
    #expect(running.text == "Every day · running now")
    #expect(running.end == .busy)

    let failed = try job(#""cron":"0 7 * * *","last_run":\#(Int64(ms - 7 * hour)),"last_status":"failed""#).rowLine(now: now, timeZone: utc)
    #expect(failed.text == "Failed 7 h ago")
    #expect(failed.warning && failed.end == .runAgain)

    let paused = try job(#""cron":"0 7 * * *","paused":true,"last_run":\#(Int64(ms - hour)),"last_status":"done""#).rowLine(now: now, timeZone: utc)
    #expect(paused.text == "Paused")
    #expect(paused.dimmed && paused.end == .chevron)

    let waiting = try job(#""cron":"0 7 * * *","next_run":\#(Int64(ms + 2 * hour))"#).rowLine(now: now, timeZone: utc)
    #expect(waiting.text == "Every day · next in 2 h")
}

@Test func agentsWithSomethingFailingComeFirstThenTheSoonestNextRun() throws {
    let ms = now.timeIntervalSince1970 * 1000
    func group(_ id: String, _ extra: String, error: String? = nil) throws -> KithScheduleGroup {
        KithScheduleGroup(id: id, title: id, schedules: [try job(#""cron":"0 7 * * *"\#(extra)"#)], error: error)
    }
    let late = try group("late", #","next_run":\#(Int64(ms + 9 * 3_600_000))"#)
    let soon = try group("soon", #","next_run":\#(Int64(ms + 3_600_000))"#)
    let failing = try group("failing", #","last_status":"failed","last_run":\#(Int64(ms - 1000))"#)
    #expect(KithScheduleGroup.busiestFirst([late, soon, failing]).map(\.id) == ["failing", "soon", "late"])
}

@Test func fortnightMarksEachDayByItsWorstRun() {
    func at(_ daysAgo: Double, _ state: String) -> KithScheduleRun {
        KithScheduleRun(at: ISO8601DateFormatter().string(from: now.addingTimeInterval(-daysAgo * 86_400)), state: state)
    }
    let days = RunDay.fortnight([at(0, "done"), at(0, "failed"), at(1, "done"), at(3, "skipped"), at(20, "done")], now: now, timeZone: utc)
    #expect(days.count == 14)
    #expect(days[13] == .failed)
    #expect(days[12] == .done)
    #expect(days[10] == .quiet)
    #expect(days.filter { $0 == .done }.count == 1)
}

@Test func runResultWordsFollowTheBoard() {
    func run(_ state: String, _ seconds: Int64? = nil) -> KithScheduleRun {
        KithScheduleRun(at: "2026-12-01T09:00:00Z", state: state, startedAt: 1_000_000, finishedAt: seconds.map { 1_000_000 + $0 * 1000 })
    }
    #expect(run("done", 40).resultText() == "Done in 40 s")
    #expect(run("done", 120).resultText() == "Done in 2 min")
    #expect(run("done", 61).resultText() == "Done in 1 min")
    #expect(run("done", 4800).resultText() == "Done in 1 h 20 min")
    #expect(run("done", 7200).resultText() == "Done in 2 h")
    // An old row without a finish: plain "Done".
    #expect(run("done").resultText() == "Done")
    #expect(run("failed", 30).resultText() == "Failed")
    #expect(run("running").resultText() == "Running")
    #expect(run("skipped").resultText() == "Skipped · Mac asleep")
    #expect(run("timeout", 1200).resultText(limit: 1200) == "Stopped at 20 min")
}
