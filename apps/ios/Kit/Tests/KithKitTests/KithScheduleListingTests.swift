import Foundation
import Testing

@testable import KithKit

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

@Test func scheduleListingReadsAgentAndBotAndToleratesTheRest() throws {
    let json = #"{"schedules":[{"id":"weekly-opportunities","cron":"0 9 * * 1","task":"x","paused":false,"last_run":null,"last_status":null,"next_run":1760000000000,"source":"s","person":"p","agent":"personal","botId":"b1","extra":1},{"nope":true},{"id":"ci-health","cron":"*/15 * * * *","agent":"devops","botId":"b2"}],"errors":{"b3":"kith failed"},"fetchedAt":5}"#
    let listing = try decode(KithScheduleListing.self, json)
    #expect(listing.schedules.count == 2 && listing.schedules[0].agent == "personal" && listing.schedules[0].botId == "b1")
    #expect(listing.schedules[0].title == "Weekly opportunities" && listing.fetchedAt == 5)
    let groups = KithScheduleGroup.group(listing, names: ["b1": "Personal", "b3": "Ada"])
    #expect(groups.map(\.title) == ["Ada", "devops", "Personal"])
    #expect(groups[0].schedules.isEmpty && groups[0].error == "kith failed")
    let empty = try decode(KithScheduleListing.self, "{}")
    #expect(empty.schedules.isEmpty && empty.errors.isEmpty)
    #expect(KithScheduleListing.isUnknownMethod(HostError.http(404, "unknown method")))
    #expect(!KithScheduleListing.isUnknownMethod(HostError.unreachable))
}
