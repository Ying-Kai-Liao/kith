import Foundation
import Testing
@testable import KithKit
@testable import KithUI

/// A host that never answers must end Keys and accounts in its error state, not on skeleton rows.
@MainActor
struct KeysStoreTimeoutTests {
    @Test func aReadThatNeverAnswersTimesOut() async {
        await #expect(throws: KeysTimeout.self) {
            try await KeysStore.withTimeout(.milliseconds(50)) { try await Task.sleep(for: .seconds(60)); return 1 }
        }
    }

    @Test func aQuickReadKeepsItsAnswer() async throws {
        let value = try await KeysStore.withTimeout(.seconds(5)) { 7 }
        #expect(value == 7)
    }
}
