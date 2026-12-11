import Foundation
import Testing
@testable import KithKit
@testable import KithUI

@MainActor @Test func modelAccountMetersListTheWeekFirstWithHowFullAndWhenItResets() {
    let now = Date(timeIntervalSince1970: 1_800_000_000)
    let account = HarnessAccount(id: "claude", harness: "claude", windows: [
        .init(name: "five_hour", percent: 24, resetsAt: now.addingTimeInterval(3_600)),
        .init(name: "seven_day", percent: 38, resetsAt: now.addingTimeInterval(3 * 86_400)),
        .init(name: "unknown_window"),
    ])
    let meters = ModelAccountPage.meters(account, now: now)
    #expect(meters.map(\.title) == ["This week", "This session"])
    #expect(meters.map(\.percent) == [38, 24])
    // A window the host gave no percent for is not drawn.
    #expect(meters.count == 2)
}

@MainActor @Test func modelAccountResetsReadsAsTimeTodayWeekdayThisWeekOtherwiseDate() {
    var calendar = Calendar.current
    calendar.timeZone = .current
    let now = calendar.date(from: DateComponents(year: 2026, month: 12, day: 9, hour: 8))!
    let later = calendar.date(from: DateComponents(year: 2026, month: 12, day: 9, hour: 15))!
    #expect(ModelAccountPage.resets(later, now: now)?.hasPrefix("Resets at ") == true)
    let thursday = calendar.date(from: DateComponents(year: 2026, month: 12, day: 10, hour: 10))!
    #expect(ModelAccountPage.resets(thursday, now: now)?.hasPrefix("Resets ") == true)
    #expect(ModelAccountPage.resets(thursday, now: now)?.hasPrefix("Resets at") == false)
    // A reset time already past says nothing rather than something stale.
    #expect(ModelAccountPage.resets(now.addingTimeInterval(-60), now: now) == nil)
}

@MainActor @Test func namesJoinWithAnd() {
    #expect(KeysAndAccountsView.names(["coder"]) == "coder")
    #expect(KeysAndAccountsView.names(["coder", "personal"]) == "coder and personal")
    #expect(KeysAndAccountsView.names(["coder", "designer", "personal"]) == "coder, designer and personal")
}
