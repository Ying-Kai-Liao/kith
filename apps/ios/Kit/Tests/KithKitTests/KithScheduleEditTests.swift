import Foundation
import Testing
@testable import KithKit

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(T.self, from: Data(json.utf8))
}

@Test func scheduleWithTriggerOnlyDecodesAndIsDescribed() throws {
    let every = try decode(KithSchedule.self, #"{"id":"check-build","cron":null,"trigger":{"type":"interval","every":7200},"task":"x","name":"Build check","timeout":600}"#)
    #expect(every.cron == nil && every.title == "Build check" && every.timeout == 600)
    #expect(every.plainCron == "Every 2 hours")
    let days = try decode(KithSchedule.self, #"{"id":"a","trigger":{"type":"interval","every":86400},"task":"x"}"#)
    #expect(days.plainCron == "Every day")
    let seconds = try decode(KithSchedule.self, #"{"id":"a","trigger":{"type":"interval","every":90},"task":"x"}"#)
    #expect(seconds.plainCron == "Every 90 seconds")
    #expect(ScheduleWords.every(120) == "Every 2 minutes" && ScheduleWords.every(30) == "Every 30 seconds")
    let once = try decode(KithSchedule.self, #"{"id":"a","trigger":{"type":"once","at":1764752400000},"task":"x"}"#)
    #expect(once.plainCron.hasPrefix("Once · "))
    let cron = try decode(KithSchedule.self, #"{"id":"a","trigger":{"type":"cron","expr":"0 9 * * 1-5","tz":"Asia/Taipei"},"task":"x"}"#)
    #expect(cron.plainCron == "Weekdays at 9:00" && cron.trigger?.tz == "Asia/Taipei")
}

@Test func scheduleWithNeitherCronNorTriggerStillDecodes() throws {
    let job = try decode(KithSchedule.self, #"{"id":"weekly-review","task":"t"}"#)
    #expect(job.cron == nil && job.trigger == nil && job.plainCron == "" && job.title == "Weekly review" && job.isEditable)
}

@Test func webhookJobsAreNotEditable() throws {
    let job = try decode(KithSchedule.self, #"{"id":"hook","trigger":{"type":"webhook"},"task":"t"}"#)
    #expect(!job.isEditable)
}

@Test func saveAnswerDecodesInfoOrError() throws {
    let refused = try decode(KithScheduleSaved.self, #"{"info":null,"error":"webhook routines come in a later update","fetchedAt":5,"id":"j"}"#)
    #expect(refused.info == nil && refused.error == "webhook routines come in a later update" && refused.id == "j")
    #expect(refused.response.info == nil)
    let saved = try decode(KithScheduleSaved.self, #"{"info":{"agent":"ada","schedules":[{"id":"j","cron":"0 9 * * *","task":"t"}]},"fetchedAt":5,"id":"j"}"#)
    #expect(saved.info?.schedules.first?.id == "j" && saved.response.info != nil)
}

@Test func runLogEntriesDecodeAndGetAWord() throws {
    let runs = try decode(KithScheduleRuns.self, #"{"runs":[{"at":"2026-11-30T09:00:00","state":"done","outcome":"ok"},{"at":"2026-11-29T09:00:00","state":"failed","why":"x"},7,{"at":"soon","state":"running"}]}"#).runs
    #expect(runs.count == 3)
    #expect(runs[0].word == "Done" && runs[0].date != nil)
    #expect(runs[1].word == "Failed" && runs[1].failed)
    #expect(runs[2].word == "Running" && runs[2].date == nil)
}

@Test func newIdIsASlugOrARandomRoutineId() {
    #expect(KithScheduleEdit.newId(name: "Morning summary!") == "morning-summary")
    #expect(KithScheduleEdit.newId(name: "  ") { "abc123" } == "routine-abc123")
    #expect(KithScheduleEdit.newId(name: "日報") { "abc123" } == "routine-abc123")
}

@Test func anOlderHostBecomesAClearError() {
    let error = KithScheduleEdit.translate(HostError.http(404, "unknown method kithScheduleSave"))
    #expect(error.localizedDescription == "Update Kith on your Mac to edit routines")
    let other = KithScheduleEdit.translate(HostError.http(500, "boom"))
    #expect(other.localizedDescription == "boom")
}
