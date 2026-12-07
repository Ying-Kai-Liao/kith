import Foundation
import KithKit
import Testing
@testable import KithUI

@MainActor private final class Sent { var ids: [String] = [] }

@MainActor private func controller(_ sent: Sent, ok: Bool = true) -> FollowUpCancels {
    FollowUpCancels(delay: .milliseconds(40)) { f in
        sent.ids.append(f.id)
        return ok
    }
}

private let followUp = KithFollowUp(id: "a", reason: "check the backup", at: .now)

@MainActor @Test func cancelSendsNothingBeforeItsUndoTimeIsUpAndUndoSendsNothing() async throws {
    let sent = Sent()
    let cancels = controller(sent)
    cancels.start(followUp)
    #expect(cancels.waiting == ["a"])
    try await Task.sleep(for: .milliseconds(10))
    #expect(sent.ids.isEmpty)
    cancels.undo("a")
    #expect(cancels.waiting.isEmpty)
    try await Task.sleep(for: .milliseconds(80))
    #expect(sent.ids.isEmpty)
}

@MainActor @Test func aDoubleCancelSendsOneRemoveAndUndoThenCancelAgainWorks() async throws {
    let sent = Sent()
    let cancels = controller(sent)
    cancels.start(followUp)
    cancels.start(followUp)
    cancels.undo("a")
    cancels.start(followUp)
    try await Task.sleep(for: .milliseconds(120))
    #expect(sent.ids == ["a"])
    // Once sent, another tap starts nothing.
    cancels.start(followUp)
    try await Task.sleep(for: .milliseconds(80))
    #expect(sent.ids == ["a"])
}

@MainActor @Test func aRefusedRemoveLetsTheRowBeCancelledAgain() async throws {
    let sent = Sent()
    let cancels = controller(sent, ok: false)
    cancels.start(followUp)
    try await Task.sleep(for: .milliseconds(120))
    cancels.start(followUp)
    try await Task.sleep(for: .milliseconds(120))
    #expect(sent.ids == ["a", "a"])
}
