import Foundation
import Testing
@testable import KithKit
@testable import KithUI

/// A host double for the guest's own accounts: the answer is set per test, and every call is recorded.
private actor FakeHost: OwnAccountsHost, GuestAccountsHost {
    var mine = HostContract.MyAccounts(accounts: [], agents: [])
    /// Answers `myAccounts` returns in turn (the last repeats), for a sign-in that finishes while polled.
    var script: [HostContract.MyAccounts] = []
    var useFails: Set<String> = []
    /// Agents whose next `myAccountUse` finds the link gone.
    var useDrops: Set<String> = []
    var connectError: Error?
    var uses: [String] = []
    var connects = 0
    var reads = 0
    var readError: Error?
    func failRead(_ error: Error?) { readError = error }
    /// How many sign-in pages were handed out, each its own address.
    func link() -> String { "https://connect.example.com/\(connects)" }
    var disconnected: [String] = []
    var sets: [String] = []
    var shares: [HostContract.GuestShare] = []
    /// Run while a call is in flight, for what happens on the screen meanwhile.
    var duringConnect: (@Sendable () async -> Void)?
    var duringRead: (@Sendable () async -> Void)?

    func whileConnecting(_ run: @escaping @Sendable () async -> Void) { duringConnect = run }
    func whileReading(_ run: @escaping @Sendable () async -> Void) { duringRead = run }
    func setMine(_ value: HostContract.MyAccounts) { mine = value }
    func setScript(_ value: [HostContract.MyAccounts]) { script = value }
    func failUse(_ agent: String) { useFails.insert(agent) }
    func dropUse(_ agent: String) { useDrops.insert(agent) }
    func failConnect(_ error: Error) { connectError = error }
    func setShares(_ value: [HostContract.GuestShare]) { shares = value }

    func myAccounts() async throws -> HostContract.MyAccounts {
        await duringRead?()
        reads += 1
        if let readError { throw readError }
        if script.count > 1 { return script.removeFirst() }
        return script.first ?? mine
    }
    func myAccountConnect(connector: String) async throws -> HostContract.MyAccountLink {
        await duringConnect?()
        if let connectError { throw connectError }
        connects += 1
        return .init(connector: connector, url: link())
    }
    func myAccountUse(agent: String, connector: String, on: Bool) async throws {
        if useFails.contains(agent) { throw HostError.http(400, "No.") }
        if useDrops.remove(agent) != nil { throw HostError.unreachable }
        uses.append("\(agent)/\(on)")
    }
    func myAccountDisconnect(connector: String) async throws { disconnected.append(connector) }
    func guestAccounts(agent: String?, person: String?) async throws -> HostContract.GuestAccounts { .init(shares: shares) }
    func setGuestAccounts(agent: String, person: String, on: Bool) async throws -> HostContract.GuestAccountsSet {
        sets.append("\(agent)/\(person)/\(on)")
        return .init(person: person, ownAccounts: on, dropped: 0)
    }
}

private let drive = OwnService.googleDrive.connector

private func account(_ state: HostContract.OwnAccountState, email: String? = "ben.l@example.com", used: [String] = []) -> HostContract.OwnAccount {
    .init(connector: drive, name: "Google Drive", state: state, email: email, usedBy: used)
}

private func agents(_ pairs: (String, Bool)...) -> [HostContract.OwnAccountAgent] { pairs.map { .init(agent: $0.0, allowed: $0.1) } }

@MainActor
private final class Opened {
    var urls: [URL] = []
}

@MainActor
@Suite struct OwnAccountsModelTests {
    @Test func theSectionStaysHiddenUntilTheOwnerAllowsIt() async {
        let host = FakeHost()
        let model = OwnAccountsModel(host: host)
        await model.load()
        #expect(!model.shows(agent: "designer"))
        await host.setMine(.init(accounts: [], agents: agents(("designer", true))))
        await model.load()
        #expect(model.shows(agent: "designer"))
        #expect(!model.shows(agent: "coder"))
    }

    @Test func anOlderHostLeavesEverythingOut() async {
        struct Old: OwnAccountsHost {
            func myAccounts() async throws -> HostContract.MyAccounts { throw HostError.http(404, "unknown method") }
            func myAccountConnect(connector: String) async throws -> HostContract.MyAccountLink { throw HostError.http(404, "unknown method") }
            func myAccountUse(agent: String, connector: String, on: Bool) async throws {}
            func myAccountDisconnect(connector: String) async throws {}
        }
        let model = OwnAccountsModel(host: Old())
        await model.load()
        #expect(model.unsupported)
        #expect(!model.shows(agent: "designer"))
    }

    @Test func rowStateFollowsTheSwitchFirstThenTheAccount() {
        let host = FakeHost()
        func state(_ account: HostContract.OwnAccount?, allowed: Bool) -> OwnAccountRowState {
            OwnAccountsModel(host: host, accounts: account.map { [$0] } ?? [], agents: agents(("designer", allowed))).state(agent: "designer", connector: drive)
        }
        #expect(state(nil, allowed: true) == .notConnected)
        #expect(state(account(.connecting, email: nil), allowed: true) == .connecting)
        #expect(state(account(.connected, used: ["designer"]), allowed: true) == .connected(email: "ben.l@example.com", using: true))
        #expect(state(account(.connected, used: ["coder"]), allowed: true) == .connected(email: "ben.l@example.com", using: false))
        #expect(state(account(.signedOut), allowed: true) == .signedOut)
        #expect(state(account(.failed, email: nil), allowed: true) == .failed)
        // Kai's switch wins over the account's own state.
        #expect(state(account(.connected, used: ["designer"]), allowed: false) == .turnedOff)
        #expect(state(account(.signedOut), allowed: false) == .turnedOff)
    }

    @Test func mixedSwitchesAcrossAgents() {
        let model = OwnAccountsModel(host: FakeHost(), accounts: [account(.connected, used: ["designer"])],
                                     agents: agents(("designer", true), ("coder", false)))
        #expect(model.allowedAgents == ["designer"])
        #expect(model.state(agent: "designer", connector: drive) == .connected(email: "ben.l@example.com", using: true))
        #expect(model.state(agent: "coder", connector: drive) == .turnedOff)
    }

    /// The account page and You > Kai are about no one agent: Kai's switch counts as off only when no agent is allowed.
    @Test func accountStateFollowsTheSwitchesFirstThenTheAccount() {
        func state(_ account: HostContract.OwnAccount?, _ allowed: [HostContract.OwnAccountAgent]) -> OwnAccountRowState {
            OwnAccountsModel(host: FakeHost(), accounts: account.map { [$0] } ?? [], agents: allowed).state(connector: drive)
        }
        let some = agents(("designer", true), ("coder", false))
        let none = agents(("designer", false), ("coder", false))
        #expect(state(nil, some) == .notConnected)
        #expect(state(account(.connecting, email: nil), some) == .connecting)
        #expect(state(account(.connected, used: ["designer"]), some) == .connected(email: "ben.l@example.com", using: true))
        #expect(state(account(.connected), some) == .connected(email: "ben.l@example.com", using: false))
        #expect(state(account(.connected, email: nil), some) == .connected(email: nil, using: false))
        #expect(state(account(.signedOut), some) == .signedOut)
        #expect(state(account(.failed, email: nil), some) == .failed)
        #expect(state(nil, none) == .turnedOff)
        for held: HostContract.OwnAccountState in [.connected, .connecting, .signedOut, .failed] {
            #expect(state(account(held, used: ["designer"]), none) == .turnedOff)
        }
        // No agent shared at all is no allowed agent.
        #expect(state(account(.connected), []) == .turnedOff)
    }

    @Test func useSwitchCallsTheHostAndMovesTheRow() async {
        let host = FakeHost()
        let model = OwnAccountsModel(host: host, accounts: [account(.connected)], agents: agents(("designer", true)))
        await model.setUse(agent: "designer", connector: drive, on: true)
        #expect(await host.uses == ["designer/true"])
        #expect(model.account(drive)?.usedBy == ["designer"])
        await model.setUse(agent: "designer", connector: drive, on: false)
        #expect(await host.uses == ["designer/true", "designer/false"])
        #expect(model.account(drive)?.usedBy == [])
    }

    @Test func aRefusedUseGoesBackAndSaysWhy() async {
        let host = FakeHost()
        await host.failUse("designer")
        await host.setMine(.init(accounts: [account(.connected)], agents: agents(("designer", false))))
        let model = OwnAccountsModel(host: host, accounts: [account(.connected)], agents: agents(("designer", true)))
        await model.setUse(agent: "designer", connector: drive, on: true)
        #expect(model.account(drive)?.usedBy == [])
        #expect(model.error == "No.")
        // It read the host again: the row now says Kai turned it off.
        #expect(model.state(agent: "designer", connector: drive) == .turnedOff)
    }

    @Test func disconnectRemovesTheAccount() async {
        let host = FakeHost()
        let model = OwnAccountsModel(host: host, accounts: [account(.connected)], agents: agents(("designer", true)))
        #expect(await model.disconnect(drive))
        #expect(await host.disconnected == [drive])
        #expect(model.account(drive) == nil)
    }

    @Test func usedLineNamesTheAgents() {
        let model = OwnAccountsModel(host: FakeHost(), accounts: [account(.connected, used: ["designer", "coder"])], agents: agents(("designer", true)))
        #expect(model.usedLine(drive) { $0.capitalized } == "Used by Designer and Coder")
        let none = OwnAccountsModel(host: FakeHost(), accounts: [account(.connected)], agents: [])
        #expect(none.usedLine(drive) { $0 } == "Used by no agent")
    }
}

@MainActor
@Suite struct OwnAccountConnectModelTests {
    private func connecting() -> HostContract.MyAccounts { .init(accounts: [account(.connecting, email: nil)], agents: agents(("designer", true), ("coder", true))) }
    private func connected() -> HostContract.MyAccounts { .init(accounts: [account(.connected)], agents: agents(("designer", true), ("coder", true))) }

    private func model(_ host: FakeHost, polls: Int = 5) -> OwnAccountConnectModel {
        OwnAccountConnectModel(host: host, agents: ["designer", "coder"], maxPolls: polls, pause: {})
    }

    @Test func everyAllowedAgentStartsOn() {
        let m = model(FakeHost())
        #expect(m.use == ["designer": true, "coder": true])
        #expect(m.chosen == ["designer", "coder"])
        #expect(m.phase == .intro)
    }

    @Test func aConnectCallsUseForEachAgentLeftOn() async {
        let host = FakeHost()
        await host.setScript([connecting(), connecting(), connected()])
        let m = model(host)
        m.use["coder"] = false
        var opened: URL?
        await m.start { opened = $0 }
        #expect(opened?.absoluteString == "https://connect.example.com/1")
        #expect(await host.uses == ["designer/true"])
        #expect(m.phase == .done(email: "ben.l@example.com", failed: []))
    }

    @Test func kaiTurningItOffMidConnectIsSaidNotHidden() async {
        let host = FakeHost()
        await host.setScript([connecting(), connected()])
        await host.failUse("coder")
        let m = model(host)
        await m.start { _ in }
        #expect(await host.uses == ["designer/true"])
        #expect(m.phase == .done(email: "ben.l@example.com", failed: [.init(agent: "coder", refusal: "No.")]))
    }

    @Test func aDroppedLinkIsOfferedAgainAndARefusalIsNot() async {
        let host = FakeHost()
        await host.setScript([connecting(), connected()])
        await host.failUse("designer")
        await host.dropUse("coder")
        let m = model(host)
        await m.start { _ in }
        #expect(m.phase == .done(email: "ben.l@example.com", failed: [.init(agent: "designer", refusal: "No."), .init(agent: "coder", refusal: nil)]))
        async let first: Void = m.retryUse()
        async let second: Void = m.retryUse()
        _ = await (first, second)
        #expect(await host.uses == ["coder/true"])
        #expect(m.phase == .done(email: "ben.l@example.com", failed: [.init(agent: "designer", refusal: "No.")]))
        // Only a refusal left: nothing to try again.
        await m.retryUse()
        #expect(await host.uses == ["coder/true"])
    }

    @Test func aSignInThatNeverFinishesBecomesTooLongThenCanStartAgain() async {
        let host = FakeHost()
        await host.setScript([connecting()])
        let m = model(host, polls: 3)
        await m.start { _ in }
        guard case .tooLong = m.phase else { Issue.record("expected tooLong, got \(m.phase)"); return }
        await host.setScript([connecting(), connected()])
        await m.start { _ in }
        #expect(await host.connects == 2)
        #expect(m.phase == .done(email: "ben.l@example.com", failed: []))
    }

    /// Both hosts list the attempt as connecting. Once it ends without an account, today's drops it from the list and
    /// the coming one keeps it as `failed`.
    @Test func anAbandonedSignInShowsFailed() async {
        let dropped = HostContract.MyAccounts(accounts: [], agents: agents(("designer", true)))
        let kept = HostContract.MyAccounts(accounts: [account(.failed, email: nil)], agents: agents(("designer", true)))
        for ended in [dropped, kept] {
            // Seen while waiting, and ended before the first look after the browser.
            for script in [[connecting(), connecting(), ended], [connecting(), ended]] {
                let host = FakeHost()
                await host.setScript(script)
                let m = model(host)
                await m.start { _ in }
                #expect(m.phase == .failed)
                #expect(await host.uses.isEmpty)
            }
        }
    }

    @Test func anOlderAccountListedInsteadIsNeitherSuccessNorFailure() async {
        // Today's host lists the older account and not the new attempt.
        for older in [account(.signedOut), account(.failed)] {
            let host = FakeHost()
            await host.setScript([.init(accounts: [older], agents: agents(("designer", true)))])
            let m = model(host, polls: 3)
            await m.start { _ in }
            guard case .tooLong = m.phase else { Issue.record("expected tooLong, got \(m.phase)"); continue }
            #expect(await host.uses.isEmpty)
        }
        let host = FakeHost()
        await host.setScript([connected()])
        let m = model(host, polls: 3)
        await m.start { _ in }
        guard case .tooLong = m.phase else { Issue.record("expected tooLong, got \(m.phase)"); return }
        #expect(await host.uses.isEmpty)
    }

    /// The coming host shows the older account as connecting, then as it was.
    @Test func aNewSignInThatEndsBesideAnOlderAccountShowsFailed() async {
        let host = FakeHost()
        await host.setScript([connecting(), .init(accounts: [account(.signedOut)], agents: agents(("designer", true)))])
        let m = model(host)
        await m.start { _ in }
        #expect(m.phase == .failed)
    }

    @Test func theHostsRefusalOfAStartIsShownAsItCame() async {
        let host = FakeHost()
        await host.failConnect(HostError.http(400, "Too many sign-ins started in the last hour; try again later."))
        let m = model(host)
        await m.start { _ in }
        #expect(m.phase == .intro)
        #expect(m.refusal == "Too many sign-ins started in the last hour; try again later.")
        #expect(await host.connects == 0)
    }

    @Test func tryAgainAfterWaitingTooLongOpensANewPage() async {
        let host = FakeHost()
        await host.setScript([connecting()])
        let m = model(host, polls: 2)
        var opened: [String] = []
        await m.start { opened.append($0.absoluteString) }
        await m.start { opened.append($0.absoluteString) }
        #expect(opened == ["https://connect.example.com/1", "https://connect.example.com/2"])
        // The host's hourly limit says so in its own words.
        await host.failConnect(HostError.http(400, "Too many sign-ins started in the last hour; try again later."))
        await m.start { opened.append($0.absoluteString) }
        #expect(m.phase == .intro)
        #expect(m.refusal == "Too many sign-ins started in the last hour; try again later.")
        #expect(opened.count == 2)
    }

    /// The buttons call `begin()`: both taps land before the first sign-in has run at all.
    @Test func aDoubleTapStartsOneSignIn() async {
        let host = FakeHost()
        await host.setScript([connecting(), connected()])
        let m = model(host)
        m.begin { _ in }
        m.begin { _ in }
        await m.signIn?.value
        #expect(await host.connects == 1)
        #expect(m.phase == .done(email: "ben.l@example.com", failed: []))
    }

    @Test func aSheetClosedWhileThePageIsBeingMadeNeverOpensIt() async {
        // Closed while the host makes the page, and while the accounts are read after it.
        for duringRead in [false, true] {
            let host = FakeHost()
            await host.setScript([connecting()])
            let m = model(host)
            let close: @Sendable () async -> Void = { await m.stop() }
            if duringRead { await host.whileReading(close) } else { await host.whileConnecting(close) }
            let opened = Opened()
            m.begin { opened.urls.append($0) }
            await m.signIn?.value
            #expect(opened.urls.isEmpty)
            #expect(m.phase == .intro)
        }
    }

    @Test func tappingContinueTwiceMakesOneSignIn() async {
        let host = FakeHost()
        await host.setScript([connecting(), connected()])
        let m = model(host)
        async let first: Void = m.start { _ in }
        async let second: Void = m.start { _ in }
        _ = await (first, second)
        #expect(await host.connects == 1)
    }
}

/// The sheet a test closes from inside a poll.
@MainActor
private final class Sheet {
    var model: OwnAccountConnectModel?
    func close() { model?.stop() }
}

@MainActor
@Suite struct OwnAccountKeptTests {
    private let both = agents(("designer", true), ("coder", true))
    private func list(_ account: HostContract.OwnAccount?) -> HostContract.MyAccounts { .init(accounts: account.map { [$0] } ?? [], agents: both) }
    private var connecting: HostContract.MyAccounts { list(account(.connecting, email: nil)) }
    private var connected: HostContract.MyAccounts { list(account(.connected)) }

    /// A sheet closed while Google's page is open: at its first look after the browser.
    private func closedSheet(_ host: FakeHost, _ kept: OwnAccountKept, off: [String] = [], listing: HostContract.MyAccounts? = nil) async {
        await host.setScript([listing ?? connecting])
        let sheet = Sheet()
        let m = OwnAccountConnectModel(host: host, agents: ["designer", "coder"], kept: kept, maxPolls: 3, pause: { await sheet.close() })
        sheet.model = m
        for agent in off { m.use[agent] = false }
        m.begin { _ in }
        await m.signIn?.value
    }

    @Test func theChosenAgentsAreTurnedOnOnceWhenSeenConnected() async {
        let host = FakeHost()
        let kept = OwnAccountKept()
        await closedSheet(host, kept, off: ["coder"])
        let first = OwnAccountsModel(host: host, kept: kept)
        let second = OwnAccountsModel(host: host, kept: kept)
        await first.load()
        #expect(await host.uses.isEmpty)
        await host.setScript([connected])
        async let one: Void = first.load()
        async let two: Void = second.load()
        _ = await (one, two)
        await first.load()
        #expect(await host.uses == ["designer/true"])
    }

    @Test func aSignInThatEndedWithoutAnAccountDropsTheChoice() async {
        // Today's host drops it from the list, the coming one keeps it as failed.
        for ended in [list(nil), list(account(.failed, email: nil))] {
            let host = FakeHost()
            let kept = OwnAccountKept()
            await closedSheet(host, kept)
            let model = OwnAccountsModel(host: host, kept: kept)
            for answer in [ended, connected] {
                await host.setScript([answer])
                await model.load()
            }
            #expect(await host.uses.isEmpty)
        }
    }

    @Test func anOlderConnectedAccountDoesNotTakeTheChoice() async {
        let host = FakeHost()
        let kept = OwnAccountKept()
        await closedSheet(host, kept, listing: connected)
        await OwnAccountsModel(host: host, kept: kept).load()
        #expect(await host.uses.isEmpty)
    }

    @Test func anOlderSignedOutAccountKeepsTheChoiceUntilConnected() async {
        let host = FakeHost()
        let kept = OwnAccountKept()
        await closedSheet(host, kept, off: ["coder"], listing: list(account(.signedOut)))
        let model = OwnAccountsModel(host: host, kept: kept)
        await model.load()
        await host.setScript([connected])
        await model.load()
        #expect(await host.uses == ["designer/true"])
        #expect(model.account(drive)?.usedBy == ["designer"])
    }

    @Test func aSheetThatStayedOpenLeavesNothingToDoAgain() async {
        let host = FakeHost()
        let kept = OwnAccountKept()
        await host.setScript([connecting, connected])
        let m = OwnAccountConnectModel(host: host, agents: ["designer", "coder"], kept: kept, maxPolls: 3, pause: {})
        await m.start { _ in }
        m.stop()
        await OwnAccountsModel(host: host, kept: kept).load()
        #expect(await host.uses == ["designer/true", "coder/true"])
    }

    @Test func aSwitchFlippedByHandWins() async {
        let host = FakeHost()
        let kept = OwnAccountKept()
        await closedSheet(host, kept)
        let model = OwnAccountsModel(host: host, kept: kept)
        await model.load()
        await model.setUse(agent: "coder", connector: drive, on: false)
        await host.setScript([connected])
        await model.load()
        #expect(await host.uses == ["coder/false", "designer/true"])
    }

    @Test func anAgentNoLongerAllowedStaysOff() async {
        let host = FakeHost()
        let kept = OwnAccountKept()
        await closedSheet(host, kept)
        await host.setScript([.init(accounts: [account(.connected)], agents: agents(("designer", true), ("coder", false)))])
        await OwnAccountsModel(host: host, kept: kept).load()
        #expect(await host.uses == ["designer/true"])
    }

    @Test func aRefusalIsSaidOnceAndADroppedLinkIsTriedOnceMore() async {
        let host = FakeHost()
        let kept = OwnAccountKept()
        await closedSheet(host, kept)
        await host.failUse("designer")
        await host.dropUse("coder")
        await host.setScript([connected])
        let model = OwnAccountsModel(host: host, kept: kept)
        await model.load()
        #expect(model.error == "No.")
        #expect(await host.uses.isEmpty)
        await model.load()
        await model.load()
        #expect(await host.uses == ["coder/true"])
        #expect(model.error == "No.")
    }

    @Test func aLinkDroppedTwiceIsGivenUp() async {
        let host = FakeHost()
        let kept = OwnAccountKept()
        await closedSheet(host, kept, off: ["coder"])
        await host.setScript([connected])
        let model = OwnAccountsModel(host: host, kept: kept)
        for _ in 0..<2 {
            await host.dropUse("designer")
            await model.load()
        }
        await model.load()
        #expect(await host.uses.isEmpty)
    }

    @Test func aNewSignInOrADisconnectDropsTheChoice() async {
        for disconnects in [true, false] {
            let host = FakeHost()
            let kept = OwnAccountKept()
            await closedSheet(host, kept)
            let model = OwnAccountsModel(host: host, kept: kept)
            if disconnects {
                await model.disconnect(drive)
            } else {
                await host.failConnect(HostError.http(400, "No."))
                await OwnAccountConnectModel(host: host, agents: ["designer"], kept: kept, pause: {}).start { _ in }
            }
            await host.setScript([connected])
            await model.load()
            #expect(await host.uses.isEmpty)
        }
    }
}

@MainActor
@Suite struct OwnAccountWatchTests {
    private func list(_ state: HostContract.OwnAccountState) -> HostContract.MyAccounts {
        .init(accounts: [account(state)], agents: agents(("designer", true)))
    }

    @Test func itReadsUntilTheSignInIsNoLongerWaiting() async {
        let host = FakeHost()
        await host.setScript([list(.connecting), list(.connecting), list(.connected)])
        let model = OwnAccountsModel(host: host)
        await model.load()
        await model.watch(maxPolls: 10, pause: {})
        #expect(await host.reads == 3)
        #expect(model.state(agent: "designer", connector: drive) == .connected(email: "ben.l@example.com", using: false))
    }

    @Test func itStopsAfterTheLastRead() async {
        let host = FakeHost()
        await host.setScript([list(.connecting)])
        let model = OwnAccountsModel(host: host)
        await model.load()
        await model.watch(maxPolls: 3, pause: {})
        #expect(await host.reads == 4)
    }

    @Test func aFailedReadIsSaidUntilTheNextGoodOne() async {
        let host = FakeHost()
        await host.setScript([list(.connecting)])
        let model = OwnAccountsModel(host: host)
        await model.load()
        await host.failRead(HostError.unreachable)
        await model.load()
        #expect(model.error != nil)
        await host.failRead(nil)
        await model.load()
        #expect(model.error == nil)
    }
}

@MainActor
@Suite struct GuestAccountsModelTests {
    private func share(_ on: Bool, services: [String] = []) -> HostContract.GuestShare {
        .init(agent: "designer", person: "ben", ownAccounts: on, services: services)
    }

    @Test func theSwitchIsOffByDefaultAndFollowsTheHostAnswer() async {
        let host = FakeHost()
        let model = GuestAccountsModel(host: host, shares: [share(false)])
        #expect(!model.isOn(agent: "designer", person: "ben"))
        #expect(!model.isOn(agent: "designer", person: "nobody"))
        #expect(await model.set(true, agent: "designer", person: "ben"))
        #expect(await host.sets == ["designer/ben/true"])
        #expect(model.isOn(agent: "designer", person: "ben"))
    }

    @Test func turningOffAsksOnlyWhileTheGuestUsesAnAccount() {
        let using = GuestAccountsModel(host: FakeHost(), shares: [share(true, services: [drive])])
        #expect(using.asksBeforeOff(agent: "designer", person: "ben"))
        #expect(using.services(agent: "designer", person: "ben").map(\.name) == ["Google Drive"])
        let idle = GuestAccountsModel(host: FakeHost(), shares: [share(true)])
        #expect(!idle.asksBeforeOff(agent: "designer", person: "ben"))
        let off = GuestAccountsModel(host: FakeHost(), shares: [share(false)])
        #expect(!off.asksBeforeOff(agent: "designer", person: "ben"))
    }

    @Test func turningOffClearsTheServicesListed() async {
        let model = GuestAccountsModel(host: FakeHost(), shares: [share(true, services: [drive])])
        #expect(await model.set(false, agent: "designer", person: "ben"))
        #expect(model.services(agent: "designer", person: "ben").isEmpty)
    }

    @Test func aHostWithoutTheMethodHidesTheSwitch() async {
        let model = GuestAccountsModel(host: NoGuestAccountsHost())
        await model.load()
        #expect(model.unsupported)
    }
}

@Suite struct OwnAccountWordsTests {
    @Test func theSpecCopy() {
        #expect(OwnAccountWords.switchTitle("Ben") == "Can use Ben's accounts")
        #expect(OwnAccountWords.turnOffTitle(person: "Ben", agent: "designer") == "Stop designer using Ben's accounts?")
        #expect(OwnAccountWords.turnOffMessage(person: "Ben", agent: "designer", service: "Google Drive")
                == "designer stops reading Ben's Google Drive now. Ben stays connected and sees it's off.")
        #expect(OwnAccountWords.privacy(person: "Ben", agent: "designer", computer: "Studio Mac")
                == "Ben signs in on Ben's own device, read only. The sign-in is kept in your Composio account; what designer reads for Ben is saved on Studio Mac. designer uses it in Ben's chats only.")
        #expect(OwnAccountWords.connectTitle(agents: ["designer"], owner: "Kai", service: "Google Drive") == "Let designer read your Google Drive")
        #expect(OwnAccountWords.connectTitle(agents: ["designer", "coder"], owner: "Kai", service: "Google Drive") == "Let Kai's agents read your Google Drive")
        #expect(OwnAccountWords.readOnlyLine(agents: ["a", "b"], owner: "Kai") == "Kai's agents can find and read files. Nothing gets changed, shared or deleted.")
        #expect(OwnAccountWords.readOnlyLine(agents: ["designer"], owner: "Kai") == "designer can find and read files. Nothing gets changed, shared or deleted.")
        #expect(OwnAccountWords.keptLine(agents: ["a", "b"], owner: "Kai", computer: "Studio Mac")
                == "What Kai's agents read is saved on Studio Mac. The sign-in sits in Kai's Composio account, so Kai could open your Drive too.")
        #expect(OwnAccountWords.chose(service: "Google Drive", person: "Ben", agent: "designer") == "Google Drive · Ben chose it for designer")
        #expect(OwnAccountWords.askOwnerDraft(agent: "designer", service: "Google Drive") == "Could designer use my Google Drive again?")
        #expect(OwnAccountWords.disconnectMessage(owner: "Kai") == "Kai's agents stop reading it now, and the sign-in is deleted from Kai's side.")
        #expect(OwnAccountWords.leaveMessage(agents: ["designer", "coder"], owner: "Kai", service: "Google Drive")
                == "designer and coder leave your Kith, and your Google Drive sign-in is deleted from Kai's side. Your chat with Kai stays.")
        #expect(OwnAccountWords.removedLine(owner: "Kai", service: "Google Drive")
                == "Any Google Drive sign-in connected for Kai's agents was deleted.")
        #expect(OwnAccountWords.connected(["designer"]) == "Connected. designer can read your Drive now.")
        #expect(OwnAccountWords.stillWaiting == "Still waiting. Try again for a new sign-in page, or close this and try later.")
        #expect(OwnAccountWords.connectedNoAgent == "Connected, but no agent can use it yet.")
        #expect(OwnAccountWords.notReached(computer: "Studio Mac") == "Couldn't reach Studio Mac.")
    }
}

@Suite struct OwnerChatTests {
    private func contact(_ id: String, _ name: String, computer: String? = nil, live: Bool = true) -> Contact {
        var c = Contact(contactId: id, other: ContactPerson(userId: id, name: name), role: .invitee, epoch: 1, base: 0, live: live)
        if let computer { c.directory = ContactDirectory(devices: [], computers: [DirectoryComputer(userId: id, computerId: computer, signKey: "s", boxKey: "b")]) }
        return c
    }

    @Test func theOwnerIsTheContactWhoseComputerRunsTheAgent() {
        let contacts = [contact("a", "Kai"), contact("b", "K", computer: "mac-1")]
        #expect(OwnerChat.contact(owner: "Kai", computerId: "mac-1", in: contacts)?.contactId == "b")
    }

    @Test func withoutAComputerMatchTheNameThenTheOnlyLiveChat() {
        #expect(OwnerChat.contact(owner: "kai", in: [contact("a", "Kai"), contact("b", "Mia")])?.contactId == "a")
        #expect(OwnerChat.contact(owner: "Kai", in: [contact("b", "Mia"), contact("c", "Old", live: false)])?.contactId == "b")
        #expect(OwnerChat.contact(owner: "Kai", in: [contact("b", "Mia"), contact("d", "Sam")]) == nil)
    }
}
