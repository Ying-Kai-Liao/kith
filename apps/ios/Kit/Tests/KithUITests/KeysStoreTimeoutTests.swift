import Foundation
import Testing
@testable import KithKit
@testable import KithUI

/// A host that never answers must end Keys and accounts in its error state, not on skeleton rows.
/// The timer is injected (`withTimeout`'s `sleep`), so these tests never race real time against main-actor work:
/// a scheduler that starves the main actor for a minute must not turn a passing read into a timeout.
@MainActor
struct KeysStoreTimeoutTests {
    /// The timer fires at once, so the read is the one that loses; the read is cancelled rather than left sleeping.
    @Test func aReadThatNeverAnswersTimesOut() async {
        await #expect(throws: KeysTimeout.self) {
            try await KeysStore.withTimeout(.seconds(15), sleep: { _ in }) { try await Task.sleep(for: .seconds(60)); return 1 }
        }
    }

    /// The timer never fires on its own; it ends only when the group cancels it after the read answers.
    @Test func aQuickReadKeepsItsAnswer() async throws {
        let value = try await KeysStore.withTimeout(.seconds(15), sleep: { _ in try await Task.sleep(for: .seconds(3600)) }) { 7 }
        #expect(value == 7)
    }
}
