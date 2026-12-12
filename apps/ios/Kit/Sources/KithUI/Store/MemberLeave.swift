import KithKit
import Foundation

/// What Leave needs from the app; faked in tests.
@MainActor
public protocol MemberLeaveDeps {
    /// `POST v1/computers/<id>/leave`; the cloud answers ok again on a repeat.
    func leave(_ computer: ComputerID, membershipId: String) async throws
    /// The computer is gone from this phone (its chats, tokens and cache).
    func forget(_ computer: ComputerID)
    func refresh() async
}

/// A member's own "Leave <name>'s agents": one leave call per computer of that sharer where this account is a member.
/// The cloud is the authority, so a Mac that sleeps is no failure; the Mac forgets the person on its next pull.
public enum MemberLeave {
    public enum Outcome: Equatable, Sendable {
        case left
        case failed(Failure)
    }

    /// What the page's alert says: a title, a detail, and whether its button tries again.
    public struct Failure: Equatable, Sendable {
        public var title: String
        public var detail: String
        /// False when only Macs that need an update are left: trying again changes nothing.
        public var canRetry: Bool

        public init(title: String, detail: String, canRetry: Bool = true) {
            self.title = title
            self.detail = detail
            self.canRetry = canRetry
        }
    }

    /// The sharer's computers where this account is a member, with what the page knows of each.
    public struct Target: Equatable, Sendable {
        public var computerId: ComputerID
        public var name: String
        /// Nil on a cloud that does not send it yet: never left, counted as refused.
        public var membershipId: String?
        /// The Mac's last Hello said it forgets a member who left.
        public var reported: Bool

        public init(computerId: ComputerID, name: String, membershipId: String?, reported: Bool) {
            self.computerId = computerId
            self.name = name
            self.membershipId = membershipId
            self.reported = reported
        }
    }

    /// Whether the row shows: outside the demo only when at least one of the sharer's computers reported it, last time it
    /// was heard from (never heard from: hidden, so an old Mac never offers a Leave that would strand its lends).
    public static func canLeave(_ targets: [Target]) -> Bool { targets.contains { $0.reported } }

    /// The sharer's member computers, from the cloud's list and the Hellos kept per computer. `ids` are the computers
    /// the page counts as that sharer's.
    public static func targets(ids: [ComputerID], cloud: [CloudComputer], reported: [ComputerID: Bool]) -> [Target] {
        ids.compactMap { id in
            guard let computer = cloud.first(where: { $0.computerId == id }), computer.role == .member else { return nil }
            return Target(computerId: id, name: computer.name, membershipId: computer.membershipId, reported: reported[id] == true)
        }
    }

    @MainActor public static func leave(_ targets: [Target], owner: String, deps: any MemberLeaveDeps) async -> Outcome {
        var left: [String] = []
        var failed: [String] = []
        // Never called: an old Mac or cloud, which is not the same as a call that did not answer.
        var skipped: [String] = []
        var offline = true
        for target in targets {
            // An old computer (no reported leave) or an old cloud (no membership id) is not left: a wrong call would
            // end nothing, or the wrong membership.
            guard target.reported, let membership = target.membershipId else {
                skipped.append(target.name)
                continue
            }
            do {
                try await deps.leave(target.computerId, membershipId: membership)
                deps.forget(target.computerId)
                left.append(target.name)
            } catch {
                failed.append(target.name)
                if !isOffline(error) { offline = false }
            }
        }
        if !left.isEmpty { await deps.refresh() }
        if failed.isEmpty && skipped.isEmpty { return .left }
        if left.isEmpty {
            return .failed(offline && !failed.isEmpty && skipped.isEmpty ? MemberLeaveWords.noConnection(owner: owner) : MemberLeaveWords.refused(owner: owner))
        }
        return .failed(MemberLeaveWords.partial(left: left, failed: failed, skipped: skipped))
    }

    private static func isOffline(_ error: Error) -> Bool { error is URLError }
}

/// The page's words for Leave (designer, 2026-12-12).
public enum MemberLeaveWords {
    public static func row(owner: String) -> String { "Leave \(InviteeCrew.possessive(owner)) agents" }
    public static let leaving = "Leaving…"
    public static func title(owner: String) -> String { "Leave \(InviteeCrew.possessive(owner)) agents?" }

    /// `services` are the sign-ins this person connected on the sharer's computer, by name.
    public static func message(owner: String, services: [String]) -> String {
        let name = InviteeCrew.possessive(owner)
        let first = services.isEmpty
            ? "\(name) agents and rooms stop working for you on all your devices."
            : "\(name) agents and rooms stop working for you on all your devices, and your \(OwnAccountWords.list(services)) sign-in is deleted."
        return "\(first) \(owner) sees that you left, and has to share again for you to come back."
    }

    private static func couldntLeave(_ owner: String, _ detail: String) -> MemberLeave.Failure {
        MemberLeave.Failure(title: "Couldn't leave \(InviteeCrew.possessive(owner)) agents", detail: detail)
    }
    public static func noConnection(owner: String) -> MemberLeave.Failure { couldntLeave(owner, "No connection. Nothing changed.") }
    public static func refused(owner: String) -> MemberLeave.Failure { couldntLeave(owner, "Nothing changed.") }

    /// Some computers were left. A call that failed says it didn't answer, with Try again; Macs never called (they need
    /// an update) say so and offer no button. Both kinds left: the didn't-answer form.
    public static func partial(left: [String], failed: [String], skipped: [String] = []) -> MemberLeave.Failure {
        let title = "Left on \(OwnAccountWords.list(left))"
        if !failed.isEmpty { return MemberLeave.Failure(title: title, detail: "\(OwnAccountWords.list(failed)) didn't answer.") }
        let verb = skipped.count == 1 ? "needs" : "need"
        let them = skipped.count == 1 ? "it" : "them"
        return MemberLeave.Failure(title: title, detail: "\(OwnAccountWords.list(skipped)) \(verb) a Kith update before you can leave \(them).", canRetry: false)
    }
    public static func toast(owner: String) -> String { "You left \(InviteeCrew.possessive(owner)) agents. Your chat with \(owner) stays." }
}
