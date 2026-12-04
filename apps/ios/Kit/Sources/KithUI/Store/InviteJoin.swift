import KithKit
import Foundation

/// The invitee's side of an invite link, as steps the app can show.
public enum InviteJoinStep: Equatable, Sendable {
    case signingIn, joining, asking, connecting, proving, done
    /// Signed in on the computer, and the owner hasn't let the person in yet; the join asks again by itself until they do.
    case waitingOnOwner
    /// Paused until the computer is reachable; finishes by itself when it is.
    case waiting
    case failed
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

    public var isFinished: Bool { step == .done || step == .failed }
}

/// Where a computer's store gets a sign-in to prove an invite with (see `InviteJoinDeps.proofToken`).
public typealias ProofTokenSource = @MainActor @Sendable () async -> String?

/// What the join needs from the app; faked in tests.
@MainActor
public protocol InviteJoinDeps {
    var isSignedIn: Bool { get }
    /// Returns once the account is signed in (the person picks Apple, Google or GitHub on the sheet).
    func waitForSignIn() async throws
    /// `POST /v1/invites/<id>/accept` with `{token: h1}`.
    func accept(inviteId: String, proof: String) async throws -> InviteAccepted
    /// Keeps the token for this computer so a reconnect can prove again. Throws when it can't be stored.
    func keep(_ invite: StoredInvite, for computer: ComputerID) throws
    /// Asks the computer for access (`POST /v1/computers/<c>/access-requests`); asking twice is harmless.
    /// False while the computer is offline: it is asked again when it is back. The request's six digits are in
    /// `AccountStore.pendingAccess` until it is answered (an invited person's device is approved by the computer itself).
    func requestAccess(_ computer: ComputerID) async throws -> Bool
    /// The connection to that computer once access is granted (it waits for the answer), or nil while it is offline.
    func connect(_ computer: ComputerID) async throws -> (any InviteHost)?
    /// A JWT of the Clerk template `kith-host-proof` for the signed-in account, which the computer checks itself. Nil
    /// when there is none (no such template yet, or signed out): the join then shows the link's token, as it always did.
    func proofToken() async -> String?
    /// The wait before ask number `attempt` (1, 2, ...) while the owner hasn't answered.
    func pause(attempt: Int) async throws
}

public extension InviteJoinDeps {
    func proofToken() async -> String? { nil }
    func pause(attempt: Int) async throws { try await Task.sleep(for: InviteJoin.backoff(attempt)) }
}

public enum InviteJoin {
    /// Under the invite's rows: where the person's chats live, and the one reason to stop.
    public static func trustLine(owner: String) -> String {
        "Your chats with these agents are kept on \(owner)'s Mac. Only join if you know \(owner)."
    }

    /// Whether the join may start: signing in IS the accept, so it starts the moment the account is signed in, once.
    public static func shouldStart(signedIn: Bool, started: Bool) -> Bool { signedIn && !started }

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
    /// the same membership for the same account, and the token is proved again.
    @MainActor
    @discardableResult
    public static func run(_ link: InviteLink, deps: some InviteJoinDeps, report: (InviteJoinState) -> Void) async -> InviteJoinState {
        func end(_ state: InviteJoinState) -> InviteJoinState { report(state); return state }
        func failed(_ message: String, _ id: ComputerID?) -> InviteJoinState { end(InviteJoinState(.failed, computerId: id, message: message)) }

        if !deps.isSignedIn {
            report(InviteJoinState(.signingIn, computerId: link.computerId))
            do { try await deps.waitForSignIn() } catch { return failed(words(error, fallback: "Sign-in was cancelled."), link.computerId) }
        }

        report(InviteJoinState(.joining, computerId: link.computerId))
        var computer = link.computerId
        do {
            // Only h1 leaves for the cloud; the token stays here and goes to the computer.
            let joined = try await deps.accept(inviteId: link.inviteId, proof: link.proof)
            if !joined.computerId.isEmpty { computer = joined.computerId }
        } catch {
            return failed(acceptText(error), link.computerId)
        }
        do {
            try deps.keep(StoredInvite(inviteId: link.inviteId, token: link.token), for: computer)
        } catch {
            // Never go on without a safe place for the token: a reconnect couldn't prove again.
            return failed("Can't store this invite safely on this iPhone, so it wasn't used. Check your passcode and try the link again.", computer)
        }

        report(InviteJoinState(.asking, computerId: computer))
        do {
            guard try await deps.requestAccess(computer) else {
                return end(InviteJoinState(.waiting, computerId: computer, message: "Waiting for a yes. This finishes by itself."))
            }
        } catch {
            if (error as? CloudError).map({ $0.isTransient || $0.status == 0 }) ?? (error is URLError) {
                return end(InviteJoinState(.waiting, computerId: computer, message: "Couldn't reach the Kith cloud. This finishes when you open Kith again."))
            }
            return failed(words(error, fallback: "Couldn't ask for access."), computer)
        }

        report(InviteJoinState(.connecting, computerId: computer))
        let host: (any InviteHost)?
        do { host = try await deps.connect(computer) } catch {
            return failed(words(error, fallback: "Couldn't connect."), computer)
        }
        guard let host else {
            return end(InviteJoinState(.waiting, computerId: computer, message: "Waiting for a yes. This finishes by itself."))
        }

        report(InviteJoinState(.proving, computerId: computer))
        do {
            // The first call to the computer; until it succeeds, it refuses everything else. The link's token always goes
            // (the computer checks it first, and a link holder is let in at once); a sign-in the computer can check goes
            // beside it, or alone when there is no token: the computer then lets the person in when it proves the
            // address, and asks its owner when it can't.
            var idToken = await deps.proofToken()
            var answer = try await host.proveInvite(inviteId: link.inviteId, token: link.token, idToken: idToken)
            var attempt = 0
            while answer == .waiting {
                attempt += 1
                report(InviteJoinState(.waitingOnOwner, computerId: computer))
                try await deps.pause(attempt: attempt)
                // Asked again with a fresh token (they last a minute); "already shown" below is the owner's yes.
                idToken = await deps.proofToken()
                guard let idToken else { return failed("Sign in again to reach your account.", computer) }
                answer = try await host.proveInvite(inviteId: link.inviteId, token: link.token, idToken: idToken)
            }
        } catch {
            if error is CancellationError { return end(InviteJoinState(.waitingOnOwner, computerId: computer)) }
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
