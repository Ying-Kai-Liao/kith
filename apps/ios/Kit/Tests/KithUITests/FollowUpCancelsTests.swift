import Foundation
import KithKit
import Testing
@testable import KithUI

@MainActor private final class Sent { var ids: [String] = [] }

/// The Undo time, passed by hand: every wait started so far ends when `open()` is called.
private final class Gate: @unchecked Sendable {
    private let lock = NSLock()
    private var waiters: [CheckedContinuation<Void, Never>] = []
    private var opened = 0

    func wait() async {
        await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in
            lock.withLock { waiters.append(c) }
        }
    }

    /// Waits until `count` waits are parked, then lets them all go.
    func open(parked count: Int) async {
        while !lock.withLock({ waiters.count >= count + opened }) { await Task.yield() }
        let all = lock.withLock { () -> [CheckedContinuation<Void, Never>] in
            let fresh = Array(waiters[opened...])
            opened = waiters.count
            return fresh
        }
        all.forEach { $0.resume() }
    }
}

@MainActor private func controller(_ sent: Sent, gate: Gate, ok: Bool = true) -> FollowUpCancels {
    FollowUpCancels(sleep: { _ in await gate.wait() }) { f in
        sent.ids.append(f.id)
        return ok
    }
}

private let followUp = KithFollowUp(id: "a", reason: "check the backup", at: .now)

@MainActor @Test func cancelSendsNothingBeforeItsUndoTimeIsUpAndUndoSendsNothing() async throws {
    let sent = Sent()
    let gate = Gate()
    let cancels = controller(sent, gate: gate)
    cancels.start(followUp)
    #expect(cancels.waiting == ["a"] && sent.ids.isEmpty)
    cancels.undo("a")
    #expect(cancels.waiting.isEmpty)
    await gate.open(parked: 1)
    await cancels.settle()
    #expect(sent.ids.isEmpty)
}

@MainActor @Test func aDoubleCancelSendsOneRemoveAndUndoThenCancelAgainWorks() async throws {
    let sent = Sent()
    let gate = Gate()
    let cancels = controller(sent, gate: gate)
    cancels.start(followUp)
    cancels.start(followUp)
    cancels.undo("a")
    cancels.start(followUp)
    // Two waits were started in all: the first was undone, the second runs out.
    await gate.open(parked: 2)
    await cancels.settle()
    #expect(sent.ids == ["a"])
    // Once sent, another tap starts nothing.
    cancels.start(followUp)
    #expect(cancels.waiting.isEmpty)
    await cancels.settle()
    #expect(sent.ids == ["a"])
}

@MainActor @Test func aRefusedRemoveLetsTheRowBeCancelledAgain() async throws {
    let sent = Sent()
    let gate = Gate()
    let cancels = controller(sent, gate: gate, ok: false)
    cancels.start(followUp)
    await gate.open(parked: 1)
    await cancels.settle()
    cancels.start(followUp)
    await gate.open(parked: 1)
    await cancels.settle()
    #expect(sent.ids == ["a", "a"])
}
