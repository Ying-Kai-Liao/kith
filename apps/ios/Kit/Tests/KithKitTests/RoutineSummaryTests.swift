import Foundation
import Testing
@testable import KithKit

@Test func cronReadsAsWords() {
    #expect(RoutineSummary.cron("43 7 * * *") == "Every day at 7:43")
    #expect(RoutineSummary.cron("0 9 * * *") == "Every day at 9:00")
    #expect(RoutineSummary.cron("30 7 * * 1-5") == "Weekdays at 7:30")
    #expect(RoutineSummary.cron("0 10 * * 0,6") == "Weekends at 10:00")
    #expect(RoutineSummary.cron("7 20 * * 5") == "Fridays at 20:07")
    #expect(RoutineSummary.cron("0 9 * * 1") == "Mondays at 9:00")
    #expect(RoutineSummary.cron("0 9 * * 1,3,5") == "Mon, Wed and Fri at 9:00")
    #expect(RoutineSummary.cron("0 9 * * mon-wed") == "Mon, Tue and Wed at 9:00")
    #expect(RoutineSummary.cron("0 9,17 * * *") == "Every day at 9:00 and 17:00")
    #expect(RoutineSummary.cron("0 */2 * * *") == "Every 2 hours")
    #expect(RoutineSummary.cron("*/30 * * * *") == "Every 30 minutes")
    #expect(RoutineSummary.cron("0 * * * *") == "Every hour")
    #expect(RoutineSummary.cron("0 9 1 * *") == "On the 1st at 9:00")
    #expect(RoutineSummary.cron("0 9 22 * *") == "On the 22nd at 9:00")
    #expect(RoutineSummary.cron("0 9 11 * *") == "On the 11th at 9:00")
    #expect(RoutineSummary.cron("0 9 1 6 *") == nil)
    #expect(RoutineSummary.cron("*/15 9-17 * * *") == nil)
    #expect(RoutineSummary.cron("nonsense") == nil)
}

@Test func intervalsOnceAndWebhookReadAsWords() {
    #expect(ScheduleWords.every(7200) == "Every 2 hours")
    #expect(ScheduleWords.every(1800) == "Every 30 minutes")
    #expect(ScheduleWords.every(90) == "Every 90 seconds")
    // A fixed year: the weekday depends on it (7 Nov 2025 is a Friday). once() formats in the device zone.
    var parts = DateComponents(year: 2025, month: 11, day: 7, hour: 9, minute: 0)
    parts.calendar = Calendar(identifier: .gregorian)
    parts.timeZone = .current
    #expect(ScheduleWords.once(parts.date!) == "Once · Fri 7 Nov 9:00")
    #expect(ScheduleWords.webhook == "When its webhook is called")
}

@Test func theAgentPageAndRoutineRowsSayTheSameThing() throws {
    let job = try JSONDecoder().decode(KithSchedule.self, from: Data(#"{"id":"daily-news","cron":"43 7 * * *","task":"x"}"#.utf8))
    #expect(job.plainCron == "Every day at 7:43")
    #expect(job.title == "Daily news")
    let odd = try JSONDecoder().decode(KithSchedule.self, from: Data(#"{"id":"j","cron":"0 9 1 6 *","task":"x"}"#.utf8))
    #expect(odd.plainCron == "Custom schedule", "never the raw cron")
    let hook = try JSONDecoder().decode(KithSchedule.self, from: Data(#"{"id":"j","trigger":{"type":"webhook"},"task":"x"}"#.utf8))
    #expect(hook.plainCron == "When its webhook is called")
}

@Test func longTextIsCutAtAWordWithoutAnEllipsis() {
    #expect("Pages and databases".oneLine(limit: 30) == "Pages and databases")
    #expect("Read and write your repos. Also does much more.".oneLine(limit: 30) == "Read and write your repos")
    #expect("Search every channel and message in your workspace".oneLine(limit: 30) == "Search every channel")
    #expect("Read, write and organise your repos".oneLine(limit: 30) == "Read, write and organise")
    #expect("Search channels, then post messages fast".oneLine(limit: 30) == "Search channels")
    #expect("Pages and databases".oneLine(limit: 10) == "Pages")
    #expect("github".capitalisedFirst == "Github")
}

private func routine(_ triggers: [RoutineTrigger], described: [String] = [], error: String? = nil) -> Routine {
    Routine(id: "r", botId: "b", name: "n", instruction: "", triggers: triggers, enabled: true, createdAt: 0, updatedAt: 0,
            triggerDescriptions: described, nextRunAt: nil, timeoutSeconds: nil, lastError: error)
}

@Test func scheduleFallsBackToHostWordsThenRawText() {
    #expect(RoutineSummary.schedule(routine([.init(type: "interval", seconds: 3600)])) == "Every hour")
    #expect(RoutineSummary.schedule(routine([.init(type: "cron", expression: "0 9 1 * *")], described: ["Monthly on the 1st"])) == "On the 1st at 9:00")
    #expect(RoutineSummary.schedule(routine([.init(type: "cron", expression: "0 9 1 6 *")], described: ["Monthly on the 1st"])) == "Monthly on the 1st")
    #expect(RoutineSummary.schedule(routine([.init(type: "cron", expression: "0 9 1 6 *")])) == "Custom schedule")
    #expect(RoutineSummary.schedule(routine([.init(type: "webhook")])) == "When its webhook is called")
    #expect(RoutineSummary.schedule(routine([], described: ["Every day at 7:00"])) == "Every day at 7:00")
}

@Test func lastRanIsRelativeOrNever() {
    let now = Date(timeIntervalSince1970: 1_000_000)
    func run(_ agoSeconds: Double) -> RoutineRun {
        RoutineRun(id: "u", routineId: "r", botId: "b", status: "completed", createdAt: Int64((1_000_000 - agoSeconds) * 1000),
                   finishedAt: nil, detail: nil, rootId: nil)
    }
    #expect(RoutineSummary.lastRan(nil, now: now) == "Never ran")
    #expect(RoutineSummary.lastRan(run(30), now: now) == "Last ran just now")
    #expect(RoutineSummary.lastRan(run(7200), now: now) == "Last ran 2 hours ago")
    #expect(RoutineSummary.lastRan(run(90_000), now: now) == "Last ran yesterday")
    #expect(RoutineSummary.lastRan(run(400_000), now: now) == "Last ran 4 days ago")
}

@Test func attentionNamesTheProblem() {
    let r = routine([], error: "bad schedule")
    #expect(RoutineSummary.attention(r, lastRun: nil) == "Needs attention: bad schedule")
    let failed = RoutineRun(id: "u", routineId: "r", botId: "b", status: "failed", createdAt: 0, finishedAt: nil, detail: "timed out", rootId: nil)
    #expect(RoutineSummary.attention(routine([]), lastRun: failed) == "Needs attention: last run failed: timed out")
    #expect(RoutineSummary.attention(routine([]), lastRun: nil) == nil)
}

@Test func oneLineCandidatesShrinkWithoutRepeats() {
    let all = "Model-checks one writer at a time, across every claim. Extra.".oneLineCandidates()
    #expect(all.first == "Model-checks one writer at a time, across every claim")
    #expect(all.allSatisfy { !$0.hasSuffix("…") && !$0.isEmpty })
    #expect(Set(all).count == all.count)
    #expect(all.map(\.count) == all.map(\.count).sorted(by: >))
    #expect("Short".oneLineCandidates() == ["Short"])
    #expect("".oneLineCandidates().isEmpty)
}
