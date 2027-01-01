import Foundation
import KithKit
import Observation

/// What Apple's own sheet gave, for an account that signs in with Apple.
public enum AppleProof: Equatable, Sendable {
    /// The account doesn't sign in with Apple, or Apple couldn't ask: the delete goes on without a code.
    case none
    case code(String)
    /// The person closed the sheet: nothing is deleted.
    case cancelled
}

/// What the delete needs from the app.
public struct AccountDeletionSteps: Sendable {
    public var preview: @MainActor () async throws -> DeletePreview
    /// Who linked a chat app, and whether every computer could say.
    public var linked: @MainActor () async -> ([LinkedPerson], Bool)
    public var delete: @MainActor (_ appleCode: String?) async throws -> AccountDeleted
    /// Reads the sign-in service again: false once it no longer lists the account.
    public var stillHeld: @MainActor () async -> Bool
    /// Drops the deleted account from this phone, and says who takes over.
    public var forget: @MainActor () async -> String?

    public init(preview: @escaping @MainActor () async throws -> DeletePreview, linked: @escaping @MainActor () async -> ([LinkedPerson], Bool),
                delete: @escaping @MainActor (String?) async throws -> AccountDeleted, stillHeld: @escaping @MainActor () async -> Bool,
                forget: @escaping @MainActor () async -> String?) {
        self.preview = preview
        self.linked = linked
        self.delete = delete
        self.stillHeld = stillHeld
        self.forget = forget
    }
}

/// The one delete in progress. It lives above the account's stores: the account leaves before the result is read.
@MainActor
@Observable
public final class AccountDeletion {
    public enum Phase: Equatable {
        case ask(DeleteQuestion)
        case busy
        case failed(String)
        case unsure(String)
        case done(String)
    }

    public private(set) var phase: Phase?
    /// The account the question is about.
    public private(set) var userID: String?
    private var macs: [String] = []
    private var question: DeleteQuestion?
    private var steps: AccountDeletionSteps?
    private var loading = false

    /// The clouds that have answered the preview: only they can delete an account, so the row stays hidden for any other.
    public private(set) var offering: Set<String>
    /// The accounts whose delete was sent and never settled. It outlives the card and the app: noted before the request
    /// goes, and dropped only when the account is known to be deleted or that first try surely did nothing.
    private var unsettled: Set<String> {
        didSet { defaults.set(unsettled.sorted(), forKey: Self.unsettledKey) }
    }
    private let defaults: UserDefaults
    private static let key = "cloudsThatDelete"
    private static let unsettledKey = "accountDeletesUnsettled"

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        offering = Set(defaults.stringArray(forKey: Self.key) ?? [])
        unsettled = Set(defaults.stringArray(forKey: Self.unsettledKey) ?? [])
    }

    /// Asks `cloud` whether it can delete accounts. An older cloud has no such route.
    public func check(cloud: String, preview: @MainActor () async throws -> DeletePreview) async {
        do {
            _ = try await preview()
            offering.insert(cloud)
        } catch let error as CloudError where error.cloudCode == .notFound || error.status == 404 {
            offering.remove(cloud)
        } catch {
            return
        }
        defaults.set(offering.sorted(), forKey: Self.key)
    }

    /// Loads the names before the question opens; without them the words go without names.
    public func ask(userID: String, macs known: [String], shared: Bool, steps: AccountDeletionSteps) async {
        // A question left over for another account is replaced.
        guard phase == nil || (phase != .busy && userID != self.userID), !loading else { return }
        loading = true
        defer { loading = false }
        async let names = try? steps.preview()
        async let linked = steps.linked()
        let (preview, chats) = await (names, linked)
        let question = DeleteQuestion(preview: preview, macs: known, shared: shared, linked: chats.0, allChats: chats.1)
        self.userID = userID
        self.macs = preview?.macs ?? known
        self.steps = steps
        self.question = question
        phase = .ask(question)
    }

    /// Delete account, or Try again. `apple` shows Apple's sheet when the account needs it.
    public func delete(apple: @MainActor () async -> AppleProof) async {
        guard let steps, let phase, let userID else { return }
        let back: Phase?
        switch phase {
        case .ask, .failed: back = question.map(Phase.ask)
        case .unsure: back = phase
        case .busy, .done: return
        }
        self.phase = .busy
        var code: String?
        switch await apple() {
        case .cancelled:
            // Back to where they were: nothing was sent.
            self.phase = back
            return
        case .code(let given): code = given
        case .none: break
        }
        let unsureBefore = !unsettled.insert(userID).inserted
        let result: Result<AccountDeleted, any Error>
        do {
            result = .success(try await steps.delete(code))
        } catch {
            result = .failure(error)
        }
        var outcome = DeleteOutcome.of(result, unsureBefore: unsureBefore)
        // After a lost answer the account may be gone, and its session with it. A read that fails leaves it held.
        if outcome == .unsure, unsureBefore, await !steps.stillHeld() { outcome = .deleted(appleLeft: false) }
        if outcome != .unsure { unsettled.remove(userID) }
        switch outcome {
        case .failed: self.phase = .failed(outcome.words(macs: macs, left: nil))
        case .unsure: self.phase = .unsure(outcome.words(macs: macs, left: nil))
        case .deleted:
            let left = await steps.forget()
            self.phase = .done(outcome.words(macs: macs, left: left))
        }
    }

    /// Cancel, Close or Done. Nothing closes a delete that is under way.
    public func close() {
        guard phase != .busy else { return }
        phase = nil
        steps = nil
    }
}
