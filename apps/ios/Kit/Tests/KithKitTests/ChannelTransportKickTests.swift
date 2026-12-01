import Foundation
import Testing
@testable import KithKit

private let v = Vectors.shared

/// Counts dials; every dial fails, optionally after waiting on a gate so an attempt stays in flight.
private actor Dials {
    private(set) var count = 0
    private var gated = false
    private var gate: [CheckedContinuation<Void, Never>] = []
    private var reaching: [(Int, CheckedContinuation<Void, Never>)] = []

    func hold(_ on: Bool) {
        gated = on
        if !on { gate.forEach { $0.resume() }; gate = [] }
    }

    func dial() async {
        count += 1
        for (n, c) in reaching where count >= n { c.resume() }
        reaching.removeAll { count >= $0.0 }
        if gated { await withCheckedContinuation { gate.append($0) } }
    }

    /// Returns once `n` dials have happened (an event, not a poll).
    func reached(_ n: Int) async {
        if count >= n { return }
        await withCheckedContinuation { reaching.append((n, $0)) }
    }
}

private func failingDialer(_ dials: Dials) -> Dialer {
    { _ in
        await dials.dial()
        throw HostError.unreachable
    }
}

private func relayOnly() -> Computer {
    var computer = v.computer
    computer.urls = []
    computer.cloud = URL(string: "https://cloud.example.dev")
    return computer
}

/// A transport whose attempts all fail, plus the backoff entries and exits it reports. The retry delay is an hour: a
/// second dial can only come from a kick, so no test depends on how long the machine takes to do anything.
private func transport(_ dials: Dials) -> (ChannelTransport, AsyncStream<Bool>.Iterator) {
    let (backoffs, sink) = AsyncStream<Bool>.makeStream()
    let t = ChannelTransport(computer: relayOnly(), identity: v.identity, pairingCode: nil, dial: failingDialer(dials),
                             watchesNetwork: false, retryDelay: { .seconds(3600) }, onBackoff: { sink.yield($0) })
    return (t, backoffs.makeAsyncIterator())
}

/// Waits for the loop to enter a backoff (skipping the exit of an earlier one).
private func intoBackoff(_ it: inout AsyncStream<Bool>.Iterator) async {
    while let entered = await it.next() { if entered { return } }
}

@Test(.timeLimit(.minutes(5))) func kickInBackoffRetriesAtOnce() async throws {
    let dials = Dials()
    let (t, events) = transport(dials)
    var backoffs = events
    await t.start()
    await intoBackoff(&backoffs)
    #expect(await dials.count == 1)
    await t.kick()
    // The 3600 s backoff would never end by itself: the second dial is the kick.
    await dials.reached(2)
    await t.shutdown()
}

@Test(.timeLimit(.minutes(5))) func kickDuringAnAttemptStacksNothing() async throws {
    let dials = Dials()
    await dials.hold(true)
    let (t, events) = transport(dials)
    var backoffs = events
    await t.start()
    await dials.reached(1)
    #expect(await !t.inBackoff)
    await t.kick()
    await t.kick()
    #expect(await !t.kickRequested, "dropped, not remembered for the backoff to come")
    await dials.hold(false)
    // The attempt ends and the loop backs off; the early kicks were dropped, so no second dial.
    await intoBackoff(&backoffs)
    #expect(await !t.kickRequested)
    #expect(await t.inBackoff)
    #expect(await dials.count == 1)
    await t.shutdown()
}

@Test(.timeLimit(.minutes(5))) func manyKicksMakeOneAttempt() async throws {
    let dials = Dials()
    let (t, events) = transport(dials)
    var backoffs = events
    await t.start()
    await intoBackoff(&backoffs)
    await dials.hold(true)
    for _ in 0..<20 { await t.kick() }
    await dials.reached(2)
    #expect(await dials.count == 2, "one attempt, held in flight")
    #expect(await !t.inBackoff)
    await dials.hold(false)
    // The kicked attempt fails: back to waiting out the backoff, no hot loop.
    await intoBackoff(&backoffs)
    #expect(await !t.kickRequested)
    #expect(await dials.count == 2)
    await t.shutdown()
}

@Test(.timeLimit(.minutes(5))) func kickDoesNotResurrectAClosedTransport() async throws {
    let dials = Dials()
    let (t, events) = transport(dials)
    var backoffs = events
    await t.start()
    await intoBackoff(&backoffs)
    await t.shutdown()
    await t.kick()
    #expect(await !t.kickRequested)
    #expect(await dials.count == 1)
}
