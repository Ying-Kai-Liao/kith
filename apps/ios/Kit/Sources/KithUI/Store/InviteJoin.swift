import KithKit
import Foundation

/// The invitee's side of an invite link, as steps the app can show.
public enum InviteJoinStep: Equatable, Sendable {
    case signingIn, joining, asking, connecting, proving, done
    /// Paused until the computer is reachable; finishes by itself when it is.
    case waiting
    case failed
    /// Another account is signed in than the one that tapped Join: nothing more is done until it taps itself.
    case otherAccount
}

public struct InviteJoinState: Equatable, Sendable {
    public var step: InviteJoinStep
    /// The words for `failed` and `waiting`.
    public var message: String?
    /// The computer the invite is for.
    public var computerId: ComputerID?

    public init(_ step: InviteJoinStep, computerId: ComputerID? = nil, message: String? = nil) {
        self.step = step
        self.computerId = computerId
        self.message = message
    }

    public var isFinished: Bool { step == .done || step == .failed || step == .otherAccount }
}

/// What the sheet shows while the join runs.
public enum InviteScreen: Equatable, Sendable {
    case joining, waiting, failed, done
}

/// Whether the person asked to join by signing in from the sheet: from the tap on one of its sign-in buttons until
/// that sign-in ends without an account.
public struct InviteJoinWish: Equatable, Sendable {
    public private(set) var signingIn = false

    public init() {}

    public mutating func signInTapped() { signingIn = true }

    /// `busy`: a sign-in is still running, so this end was a second tap that did nothing.
    public mutating func signInEnded(signedIn: Bool, busy: Bool) {
        // Ending signed in keeps the wish: the sheet may see the account only afterwards.
        if !signedIn && !busy { signingIn = false }
    }
}

/// What the join needs from the app; faked in tests.
@MainActor
public protocol InviteJoinDeps {
    /// The account signed in, once the app has moved to its stores; nil while signed out or moving.
    var account: String? { get }
    /// Returns once the account is signed in (the person picks Apple, Google or GitHub on the sheet).
    func waitForSignIn() async throws
    /// `POST /v1/invites/<id>/accept` with `{token: h1}`.
    func accept(inviteId: String, proof: String) async throws -> InviteAccepted
    /// Keeps the token for this computer so a reconnect can prove again. Throws when it can't be stored.
    func keep(_ invite: StoredInvite, for computer: ComputerID) throws
    /// Asks the computer for access (`POST /v1/computers/<c>/access-requests`); asking twice is harmless.
    /// False while the computer is offline: it is asked again when it is back. An invited person's device is approved by
    /// the computer itself, with no code to compare.
    func requestAccess(_ computer: ComputerID) async throws -> Bool
    /// The connection to that computer once access is granted (it waits for the answer), or nil while it is offline.
    func connect(_ computer: ComputerID) async throws -> (any InviteHost)?
}

public enum InviteJoin {
    /// The words for a waiting device's six digits: a member whose account is already seated on another device has no
    /// token to show on this one, so the computer's owner compares them before letting it in.
    public static func codeLine(_ code: String) -> String {
        "Your code: \(code.prefix(3)) \(code.suffix(3)). The computer's owner may ask for these digits."
    }

    /// Under the invite's rows: where the person's chats live, and the one reason to stop.
    public static func trustLine(owner: String) -> String {
        "Your chats with these agents are kept on \(owner)'s Mac. Only join if you know \(owner)."
    }

    /// Whether the join starts when the account becomes signed in: only after a tap on the sheet (`wished`), since a
    /// restored session signs in too. Never for a used invite, which may not be theirs.
    public static func shouldStart(signedIn: Bool, started: Bool, wished: Bool, used: Bool) -> Bool {
        signedIn && !started && wished && !used
    }

    /// How long `.asking` and `.connecting` may take before the waiting screen explains the wait.
    public static let longAsk: Duration = .seconds(5)

    /// The screen for a step. `previous` is the screen now up; `asking` is how long the run has been asking or connecting.
    public static func screen(for step: InviteJoinStep, after previous: InviteScreen, asking: Duration) -> InviteScreen {
        switch step {
        case .failed: .failed
        case .done: .done
        case .waiting: .waiting
        // Later tries go through the steps again: stay on the waiting screen rather than flicker.
        case .asking, .connecting: previous == .waiting || asking >= longAsk ? .waiting : .joining
        case .otherAccount: .joining
        case .signingIn, .joining, .proving: previous == .waiting ? .waiting : .joining
        }
    }

    /// The pause before the next try, after `tries` tries that ended waiting (from 1).
    public static func retryDelay(after tries: Int) -> Duration {
        .seconds(min(5 + 2.5 * Double(tries - 1), 15))
    }

    /// Runs the join and, while it ends waiting, again after a pause, until it is done, refused or cancelled, or another
    /// account is signed in than `account`, which tapped Join (nil: the first one signed in, since signing in is the accept).
    @MainActor
    public static func keepTrying(
        _ link: InviteLink, account: String?, deps: some InviteJoinDeps,
        pause: (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
        report: (InviteJoinState) -> Void
    ) async {
        var tries = 0
        var account = account
        while !Task.isCancelled {
            // A cancelled run's errors are its own doing, so nothing more is said once cancelled.
            let end = await attempt(link, account: &account, deps: deps, retrying: tries > 0) { if !Task.isCancelled { report($0) } }
            guard end.step == .waiting else { return }
            tries += 1
            do { try await pause(retryDelay(after: tries)) } catch { return }
        }
    }

    /// The cloud couldn't be reached or couldn't answer just now, as opposed to refusing.
    private static func isOutOfReach(_ error: Error) -> Bool {
        if let e = error as? CloudError { return e.isTransient || (e.status == 0 && e.code != "badInvite") }
        return error is URLError
    }

    static func words(_ error: Error, fallback: String) -> String {
        let text = error.localizedDescription
        return text.isEmpty ? fallback : text
    }

    /// The cloud's own words for 403, 404, 409 and 410; a failed link gets a plain line.
    static func acceptText(_ error: Error) -> String {
        if let e = error as? CloudError {
            if e.status == 0 && e.code != "badInvite" { return "Can't reach the Kith cloud. Check your connection." }
            return e.errorDescription ?? "Couldn't join. Try the link again."
        }
        if error is URLError { return "Can't reach the Kith cloud. Check your connection." }
        return words(error, fallback: "Couldn't join. Try the link again.")
    }

    /// Runs the whole join and reports each step. Safe to run again after `waiting`: accepting answers
    /// the same membership for the same account, and the token is proved again. When `retrying`, a cloud that can't be
    /// reached at accept is more waiting; the first try fails, so the person hears of it at once.
    @MainActor
    @discardableResult
    public static func run(
        _ link: InviteLink, deps: some InviteJoinDeps, retrying: Bool = false, report: (InviteJoinState) -> Void
    ) async -> InviteJoinState {
        var account: String?
        return await attempt(link, account: &account, deps: deps, retrying: retrying, report: report)
    }

    /// One run, for one account: `account`, or the one signed in at its start (then set). It is looked at again after every
    /// wait on the cloud or the computer: the app's stores move with the account, so going on would keep the token and ask
    /// for access as another person.
    @MainActor
    private static func attempt(
        _ link: InviteLink, account: inout String?, deps: some InviteJoinDeps, retrying: Bool, report: (InviteJoinState) -> Void
    ) async -> InviteJoinState {
        /// How the run ends when `mine` is not the account signed in; nil while it is. Signed out is a wait: it may come back.
        func ended(for mine: String?) -> InviteJoinState? {
            if deps.account == mine { return nil }
            return end(InviteJoinState(deps.account == nil ? .waiting : .otherAccount, computerId: link.computerId))
        }
        func end(_ state: InviteJoinState) -> InviteJoinState { report(state); return state }
        func failed(_ message: String, _ id: ComputerID?) -> InviteJoinState { end(InviteJoinState(.failed, computerId: id, message: message)) }

        if deps.account == nil {
            report(InviteJoinState(.signingIn, computerId: link.computerId))
            do { try await deps.waitForSignIn() } catch { return failed(words(error, fallback: "Sign-in was cancelled."), link.computerId) }
        }
        let mine = account ?? deps.account
        account = mine
        if let end = ended(for: mine) { return end }

        report(InviteJoinState(.joining, computerId: link.computerId))
        var computer = link.computerId
        do {
            // Only h1 leaves for the cloud; the token stays here and goes to the computer.
            let joined = try await deps.accept(inviteId: link.inviteId, proof: link.proof)
            if !joined.computerId.isEmpty { computer = joined.computerId }
        } catch {
            if retrying, isOutOfReach(error) {
                return end(InviteJoinState(.waiting, computerId: link.computerId, message: "Couldn't reach the Kith cloud. This finishes when you open Kith again."))
            }
            return failed(acceptText(error), link.computerId)
        }
        if let end = ended(for: mine) { return end }
        do {
            try deps.keep(StoredInvite(inviteId: link.inviteId, token: link.token), for: computer)
        } catch {
            // Never go on without a safe place for the token: a reconnect couldn't prove again.
            return failed("Can't store this invite safely on this iPhone, so it wasn't used. Check your passcode and try the link again.", computer)
        }

        report(InviteJoinState(.asking, computerId: computer))
        do {
            guard try await deps.requestAccess(computer) else {
                return end(InviteJoinState(.waiting, computerId: computer, message: "Waiting for the computer, or for its owner to let this device in. This finishes by itself."))
            }
        } catch {
            if isOutOfReach(error) {
                return end(InviteJoinState(.waiting, computerId: computer, message: "Couldn't reach the Kith cloud. This finishes when you open Kith again."))
            }
            return failed(words(error, fallback: "Couldn't ask for access."), computer)
        }
        if let end = ended(for: mine) { return end }

        report(InviteJoinState(.connecting, computerId: computer))
        let host: (any InviteHost)?
        do { host = try await deps.connect(computer) } catch {
            return failed(words(error, fallback: "Couldn't connect."), computer)
        }
        if let end = ended(for: mine) { return end }
        guard let host else {
            return end(InviteJoinState(.waiting, computerId: computer, message: "Waiting for the computer, or for its owner to let this device in. This finishes by itself."))
        }

        report(InviteJoinState(.proving, computerId: computer))
        do {
            // The first call to the computer; until it succeeds, it refuses everything else.
            try await host.proveInvite(inviteId: link.inviteId, token: link.token)
        } catch {
            if InviteProof.isAlreadyProven(error) { return end(InviteJoinState(.done, computerId: computer)) }
            if let e = error as? HostError, e.isTransient {
                return end(InviteJoinState(.waiting, computerId: computer, message: "Lost the connection. This finishes by itself when it is back."))
            }
            return failed(words(error, fallback: "This invite wasn't accepted. Ask for a new one."), computer)
        }
        return end(InviteJoinState(.done, computerId: computer))
    }
}

/// Where the invitee lands once the join is done: the room the invite seated them in, else the first agent shared with them.
public enum InviteLanding {
    /// The id of the chat to open, or nil while nothing is known yet (the rooms and agents arrive after the join).
    public static func botId(items: [InvitePreviewItem], rooms: [HostContract.MyRoom], bots: [Bot], granted: [GrantedAgent]) -> String? {
        let rooms = rooms.sorted { $0.id < $1.id }
        for item in items where item.kind == .room {
            if let room = rooms.first(where: { $0.id == item.id })
                ?? rooms.first(where: { $0.name.caseInsensitiveCompare(item.name) == .orderedSame }) { return room.id }
        }
        if let room = rooms.first { return room.id }
        let agents = bots.filter { $0.kind == "agent" }.sorted { $0.name < $1.name }
        if let bot = InvitePreviewModel.target(for: items.filter { $0.kind == .agent }, in: agents) { return bot.id }
        for agent in granted {
            if let bot = agents.first(where: { $0.hqAgent == agent.agent || $0.id == agent.agent }) { return bot.id }
        }
        return agents.first?.id
    }
}
