import KithKit
import KithUI
import SwiftUI

/// Told when a sign-in button is tapped and when that sign-in ends. Only the invite sheet sets it: it joins only after a
/// tap of its own.
struct SignInReport {
    let started: @MainActor () -> Void
    let ended: @MainActor (_ signedIn: Bool, _ busy: Bool) -> Void
}

extension EnvironmentValues {
    @Entry var signInReport: SignInReport? = nil
}

extension AccountSession {
    /// A tap on a sign-in button. The report starts before the sign-in does, so no account can arrive ahead of it.
    func signInTapped(_ provider: SignInProvider, report: SignInReport?) {
        report?.started()
        Task {
            await signIn(provider: provider)
            report?.ended(isSignedIn, isBusy)
        }
    }
}

/// Equal access to every account provider at every sign-in entry point.
struct SignInButtons: View {
    @Environment(AccountSession.self) private var account
    @Environment(\.signInReport) private var report
    /// The in-place Add on You offers Apple and Google only.
    var includesGitHub = true

    var body: some View {
        VStack(spacing: 10) {
            if account.showsAppleSignIn || DemoScreens.active {
            Button { account.signInTapped(.apple, report: report) } label: {
                ZStack {
                    HStack(spacing: 10) {
                        Image(systemName: "apple.logo").font(.system(size: 20))
                        Text("Continue with Apple")
                    }
                    .opacity(account.isBusy ? 0 : 1)
                    if account.isBusy { Spinner(size: 18) }
                }
                .font(.headline)
                .frame(maxWidth: .infinity, minHeight: 26)
            }
            .buttonStyle(.primary)
            .disabled(account.isBusy)
            .animation(Motion.fade, value: account.isBusy)
            }
            GoogleSignInButton()
            if includesGitHub { GitHubSignInButton() }
        }
    }
}
