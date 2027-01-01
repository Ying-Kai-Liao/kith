import AuthenticationServices
import ClerkKit
import KithKit
import KithUI
import Foundation
import Observation

/// Clerk owns OAuth, session restoration and Keychain persistence. An account session
/// never grants access to a computer by itself: each one still approves this device (spec §4.2).
@MainActor
@Observable
final class AccountSession {
    private let clerk: Clerk?
    /// Main builds on the production Clerk instance only; Dev and Personal Team builds can't sign in with Apple.
    let showsAppleSignIn: Bool
    private(set) var isBusy = false
    var errorMessage: String?

    var showSwitcher = false

    struct Account: Identifiable {
        let id: String
        let sessionID: String
        let email: String
        let avatarURL: URL?
        /// How it signs in ("Apple", "Google", "GitHub"); nil for an email code.
        let signIn: String?
    }

    /// Accounts deleted from this phone: never signed in again, whatever the sign-in service still lists.
    private var forgotten: Set<String> = []

    var userID: String? {
        guard clerk?.session?.status == .active, let id = clerk?.user?.id, !forgotten.contains(id) else { return nil }
        return id
    }
    var accounts: [Account] {
        var seen = Set<String>()
        return (clerk?.auth.sessions ?? []).compactMap { session in
            guard session.status == .active, session.expireAt > .now,
                  let user = session.user, !forgotten.contains(user.id), seen.insert(user.id).inserted else { return nil }
            return Account(id: user.id, sessionID: session.id,
                           email: user.primaryEmailAddress?.emailAddress ?? "Kith account",
                           avatarURL: URL(string: user.imageUrl).flatMap { $0.scheme == "https" ? $0 : nil },
                           signIn: Self.providerName(user.externalAccounts.first?.provider))
        }
    }
    var supportsMultipleAccounts: Bool { clerk?.environment?.authConfig.singleSessionMode == false }

    var isConfigured: Bool { clerk != nil }
    /// Clerk restores the persisted Keychain session during configuration. Don't offer a fresh sign-in
    /// until that restore has completed, or an update can briefly look like a signed-out install.
    var isReady: Bool { clerk?.isLoaded ?? true }
    /// The Kith cloud (accounts and the encrypted relay); nil in builds without one.
    let cloudURL: URL?
    var isSignedIn: Bool { userID != nil }
    var email: String? { clerk?.user?.primaryEmailAddress?.emailAddress }
    /// The signed-in person's name as Clerk has it; nil when they have not set one (the email stands in).
    var displayName: String? {
        let parts = [clerk?.user?.firstName, clerk?.user?.lastName].compactMap { $0 }.filter { !$0.isEmpty }
        return parts.isEmpty ? nil : parts.joined(separator: " ")
    }
    /// The name the account has of its own, by the cloud's rule (`PersonName.account`); nil when it has none.
    var ownName: String? { PersonName.account(first: clerk?.user?.firstName, last: clerk?.user?.lastName, username: clerk?.user?.username) }
    /// Ask for a name: a signed-in account that Clerk has none for. Never decided from a computer's list, which hears of a
    /// new name later.
    var needsName: Bool { isSignedIn && clerk?.user != nil && ownName == nil }
    /// A picture the person set or their provider gave; nil when Clerk only draws its default.
    var ownPhotoURL: URL? { clerk?.user?.hasImage == true ? avatarURL : nil }

    /// Reads the account again: another device may have named it since this one restored it.
    /// False when it could not be read, so what is held may be old.
    @discardableResult func refreshUser() async -> Bool {
        guard let user = clerk?.user else { return false }
        do { _ = try await user.reload() } catch { return false }
        return true
    }

    /// Saves a typed name in Clerk. False when it did not stick.
    func setName(_ name: String) async -> Bool {
        guard let user = clerk?.user, isSignedIn else { return false }
        let parts = PersonName.split(name)
        do {
            _ = try await user.update(.init(firstName: parts.first, lastName: parts.last))
        } catch {
            return false
        }
        _ = try? await user.reload()
        return true
    }

    var avatarURL: URL? {
        guard let image = clerk?.user?.imageUrl, let url = URL(string: image), url.scheme == "https" else { return nil }
        return url
    }

    /// How the active account signs in ("Apple", "Google", "GitHub"); nil for an email code or an unknown provider.
    var signInProvider: String? {
        Self.providerName(clerk?.user?.externalAccounts.first?.provider)
    }

    private static func providerName(_ provider: String?) -> String? {
        guard let provider = provider?.lowercased() else { return nil }
        return ["apple": "Apple", "google": "Google", "github": "GitHub"][provider]
    }

    /// Each external account's own picture (Google, GitHub) that can become the profile image.
    var providerImages: [ProfileImageSource] {
        ProfileImageSource.sources(from: (clerk?.user?.externalAccounts ?? []).map { ($0.provider, $0.imageUrl) })
    }

    /// Sets the active account's profile image in Clerk, then reloads the user so every avatar updates.
    func setProfileImage(_ data: Data) async -> Bool {
        guard let user = clerk?.user, isSignedIn else { return false }
        do {
            _ = try await user.setProfileImage(imageData: data)
            _ = try await user.reload()
            return true
        } catch {
            return false
        }
    }

    init() {
        let env = ProcessInfo.processInfo.environment
        let config = Bundle.main.url(forResource: "AccountConfig", withExtension: "plist")
            .flatMap { try? Data(contentsOf: $0) }
            .flatMap { try? PropertyListDecoder().decode(Configuration.self, from: $0) }
        let resolved = AccountConfig.resolve(env: env, cloudURL: config?.cloudURL, clerkPublishableKey: config?.clerkPublishableKey)
        cloudURL = resolved.cloudURL
        showsAppleSignIn = AccountConfig.appleSignInAvailable(environment: .current, clerkPublishableKey: resolved.clerkPublishableKey)
        guard let key = resolved.clerkPublishableKey else {
            // Empty or malformed: sign-in is unavailable. Clerk would assert on a key it can't decode.
            if let raw = config?.clerkPublishableKey ?? env["KITH_CLERK_PUBLISHABLE_KEY"], !raw.isEmpty {
                NSLog("Kith: Clerk publishable key is malformed; sign-in is unavailable")
            }
            clerk = nil
            return
        }
        let scheme = Bundle.main.bundleIdentifier ?? AccountConfig.fallbackScheme(
            environment: Bundle.main.object(forInfoDictionaryKey: "KithEnvironment") as? String)
        clerk = Self.configured.get {
            Clerk.configure(publishableKey: key, options: .init(
                telemetryEnabled: false,
                redirectConfig: .init(redirectUrl: "\(scheme)://callback", callbackUrlScheme: scheme)
            ))
        }
    }

    /// Clerk is one per process; a second session (re-created, or built by a background launch) shares it.
    private static let configured = ConfigureOnce<Clerk>()

    /// The signed-in session's JWT for the Kith cloud (Clerk caches it for a minute).
    func sessionToken() async throws -> String {
        guard let clerk, isSignedIn, let token = try await clerk.auth.getToken() else { throw SessionError.signedOut }
        return token
    }

    /// The Kith cloud for `userID`'s context; nil when signed out or the build has no cloud.
    /// Requests stop working once another account becomes active, so one account's calls never carry another's token.
    func cloudClient(for userID: String?, identity: DeviceIdentity?) -> CloudClient? {
        guard let userID, let cloudURL, isConfigured else { return nil }
        return CloudClient(baseURL: cloudURL, identity: identity) { [weak self] in
            guard let self, await self.userID == userID else { throw SessionError.signedOut }
            return try await self.sessionToken()
        }
    }

    enum SessionError: LocalizedError {
        case signedOut
        var errorDescription: String? { "Sign in again to reach your account." }
    }

    enum SignInProvider: String {
        case google = "Google"
        case apple = "Apple"
        case github = "GitHub"
    }

    private static func unfinished(_ provider: SignInProvider) -> String {
        "Couldn't finish signing in with \(provider.rawValue). Try again, or pick another way."
    }

    func signIn(provider: SignInProvider = .google) async {
        guard !isBusy else { return }
        guard let clerk else {
            errorMessage = "Sign-in setup isn't finished yet. You can continue using local pairing."
            return
        }
        isBusy = true
        errorMessage = nil
        defer { isBusy = false }
        do {
            // All providers use Clerk's transfer flow and activate the same kind of session.
            let result: TransferFlowResult
            switch provider {
            case .google:
                result = try await clerk.auth.signInWithOAuth(provider: .google, prefersEphemeralWebBrowserSession: isSignedIn)
            case .github:
                result = try await clerk.auth.signInWithOAuth(provider: .github, prefersEphemeralWebBrowserSession: isSignedIn)
            case .apple:
                result = try await clerk.auth.signInWithApple()
            }
            switch result {
            case .signIn(let signIn):
                if signIn.status != .complete {
                    errorMessage = Self.unfinished(provider)
                }
            case .signUp(let signUp):
                if signUp.status != .complete {
                    errorMessage = Self.unfinished(provider)
                }
            }
            if errorMessage == nil { Analytics.shared.capture(.signedIn) }
        } catch let error as ASWebAuthenticationSessionError where error.code == .canceledLogin {
            return
        } catch let error as ASAuthorizationError where error.code == .canceled {
            return
        } catch is CancellationError {
            return
        } catch {
            errorMessage = "Couldn't sign in. Check your connection and try again."
        }
    }

    func signOut() async {
        guard !isBusy, let clerk, let sessionID = clerk.session?.id else { return }
        isBusy = true
        errorMessage = nil
        defer { isBusy = false }
        do {
            try await clerk.auth.signOut(sessionId: sessionID)
        } catch {
            errorMessage = "Couldn't sign out. Check your connection and try again."
        }
    }

    /// Every account on this device, for starting over.
    func signOutAll() async {
        guard let clerk else { return }
        isBusy = true
        errorMessage = nil
        defer { isBusy = false }
        for session in clerk.auth.sessions {
            try? await clerk.auth.signOut(sessionId: session.id)
        }
    }

    var signsInWithApple: Bool { clerk?.user?.externalAccounts.contains { $0.provider.lowercased().hasSuffix("apple") } == true }

    /// Reads the sign-in service again: false once it no longer lists the account. A read that fails leaves it listed.
    func holds(_ userID: String) async -> Bool {
        guard let clerk else { return true }
        _ = try? await clerk.refreshClient()
        return clerk.auth.sessions.contains { $0.user?.id == userID && ($0.status == .active || $0.status == .expired) }
    }

    /// Drops an account that was just deleted. Its sessions end by themselves, so unlike a sign-out this can't fail.
    /// Another account held here takes over.
    func forget(_ userID: String) async {
        forgotten.insert(userID)
        guard let clerk else { return }
        if let session = clerk.auth.sessions.first(where: { $0.user?.id == userID }) {
            try? await clerk.auth.signOut(sessionId: session.id)
        }
        _ = try? await clerk.refreshClient()
        if self.userID == nil, let next = accounts.first {
            try? await clerk.auth.setActive(sessionId: next.sessionID)
        }
    }

    func switchAccount(_ account: Account) async {
        guard !isBusy, let clerk, account.id != userID else { return }
        isBusy = true
        errorMessage = nil
        defer { isBusy = false }
        do {
            try await clerk.auth.setActive(sessionId: account.sessionID)
        } catch {
            errorMessage = "Couldn't switch accounts. Check your connection or sign in again."
        }
    }

    func handle(_ url: URL) async {
        guard let clerk else { return }
        do { try await clerk.handle(url) }
        catch { errorMessage = "Couldn't finish signing in. Please try again." }
    }

    /// `AccountConfig.plist` (`KITH_CLERK_PUBLISHABLE_KEY` / `KITH_CLOUD_URL` override it).
    private struct Configuration: Decodable {
        let clerkPublishableKey: String?
        let cloudURL: String?
    }
}
