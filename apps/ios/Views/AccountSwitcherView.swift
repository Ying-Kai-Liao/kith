import KithKit
import KithUI
import SwiftUI

struct AccountSwitcherButton: View {
    @Environment(AccountSession.self) private var account

    var body: some View {
        Button { account.showSwitcher = true } label: {
            HStack(spacing: 4) {
                AccountAvatar(url: account.avatarURL, email: account.email, size: 30)
                Image(systemName: "chevron.down")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
            }
        }
        .accessibilityLabel("Switch account")
        .accessibilityValue(account.email ?? "Local pairing")
    }
}

/// Computers (board v5): one "Macs" section of rows with a state dot and "+" in the bar for Add a Mac. The account (sign-in,
/// Switch account, Sign out) lives only on You.
struct AccountSwitcherView: View {
    /// Pushed from the You page rather than opened as a sheet.
    var pushed = false
    @Environment(AccountSession.self) private var account
    @Environment(AccountStore.self) private var accounts
    @State private var adding = false

    /// The `computers` demos show the page pushed from You, as it is in the app.
    private var isPushed: Bool {
        #if DEBUG
        if DemoScreens.isComputers || DemoScreens.isComputerPage { return true }
        #endif
        return pushed
    }

    /// The `computers` demo shows the signed-in page without a real session.
    private var signedIn: Bool {
        #if DEBUG
        if DemoScreens.isComputers || DemoScreens.isComputerPage { return true }
        #endif
        return account.isSignedIn
    }

    var body: some View {
        ScrollViewReader { proxy in
            page.task {
                #if DEBUG
                // The scrolled shot shows the end of the page, which has no account on it.
                if DemoScreens.name == "computers-bottom" {
                    try? await Task.sleep(for: .seconds(1))
                    proxy.scrollTo("computersEnd", anchor: .bottom)
                }
                #endif
            }
        }
    }

    private var page: some View {
        // Pushed from You it is a page with "+" in the bar; as a sheet of its own (no You under it) it is a root with Close,
        // which has no room for "+", so the section keeps its Add row there.
        let create: (label: String, action: () -> Void)? = isPushed ? (label: "Add a Mac", action: { adding = true }) : nil
        return InnerPage("Computers", root: !isPushed, back: "You", create: create) {
            TileIcon(systemName: "display").frame(width: 36, height: 36)
        } context: {
            EmptyView()
        } content: {
            YourDevicesSection(signedIn: signedIn, counts: .constant(ComputerCounts()),
                               addTrigger: isPushed ? $adding : nil)
                .id("computersEnd")
        }
        .refreshable { await accounts.refreshCloud() }
        .task { await accounts.refreshCloud() }
    }
}

/// You's "Switch account" row, above Sign out. Tapping it opens the accounts in place: each as a 46 pt face with how it signs in
/// under it, the current one ringed in ink, then Add, which shows the sign-in buttons right there.
struct SwitchAccountSection: View {
    @Environment(AccountSession.self) private var account
    @State private var switching = ["you-switch", "you-switch-add"].contains(DemoScreens.name ?? "")
    @State private var addingAccount = DemoScreens.name == "you-switch-add"

    /// Only a signed-in build that takes more than one account, or already holds them.
    static func offered(_ account: AccountSession) -> Bool {
        #if DEBUG
        if DemoScreens.active { return true }
        #endif
        return account.isSignedIn && (account.supportsMultipleAccounts || account.accounts.count > 1)
    }

    /// The accounts on this iPhone; the demos have no Clerk sessions, so they show two.
    private var faces: [AccountSession.Account] {
        #if DEBUG
        if DemoScreens.active {
            return [AccountSession.Account(id: "demo-1", sessionID: "s1", email: "kai@example.com", avatarURL: nil, signIn: "Apple"),
                    AccountSession.Account(id: "demo-2", sessionID: "s2", email: "ying@example.com", avatarURL: nil, signIn: "Google")]
        }
        #endif
        return account.accounts
    }

    private func isCurrent(_ item: AccountSession.Account) -> Bool {
        #if DEBUG
        if DemoScreens.active { return item.id == "demo-1" }
        #endif
        return item.id == account.userID
    }

    private var canAdd: Bool {
        #if DEBUG
        if DemoScreens.active { return true }
        #endif
        return account.supportsMultipleAccounts
    }

    var body: some View {
        if Self.offered(account) {
            VStack(alignment: .leading, spacing: 4) {
                PageGrid {
                    PageRow(title: "Switch account", subtitle: "", trailing: .disclosure(open: switching), open: { withAnimation(Motion.layout) { switching.toggle() } }) {
                        TileIcon(systemName: "arrow.triangle.2.circlepath")
                    }
                }
                if switching {
                    strip.padding(.top, 8)
                    if addingAccount {
                        SignInButtons(includesGitHub: false).padding(.top, 8).transition(.opacity.combined(with: .move(edge: .top)))
                    }
                }
            }
            .onChange(of: account.userID) { _, _ in withAnimation(Motion.layout) { addingAccount = false; switching = false } }
        }
    }

    private var strip: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(alignment: .top, spacing: 18) {
                ForEach(faces) { item in
                    let current = isCurrent(item)
                    Button { Task { await account.switchAccount(item) } } label: {
                        VStack(spacing: 6) {
                            AccountAvatar(url: item.avatarURL, email: item.email, size: 46)
                                .padding(3)
                                .overlay(Circle().strokeBorder(current ? Palette.text : .clear, lineWidth: 2))
                            Text(item.signIn ?? "Email").font(.caption).foregroundStyle(current ? Palette.text : Palette.secondary).lineLimit(1)
                        }
                    }
                    .buttonStyle(PressScale())
                    .disabled(account.isBusy || current)
                    .accessibilityLabel(item.email)
                    .accessibilityAddTraits(current ? .isSelected : [])
                }
                if canAdd {
                    Button { withAnimation(Motion.layout) { addingAccount.toggle() } } label: {
                        VStack(spacing: 6) {
                            Image(systemName: "plus")
                                .font(.system(size: 18, weight: .medium))
                                .foregroundStyle(Palette.secondary)
                                .frame(width: 52, height: 52)
                                .background(Palette.bubbleAgent, in: Circle())
                            Text("Add").font(.caption).foregroundStyle(Palette.secondary)
                        }
                    }
                    .buttonStyle(PressScale())
                    .disabled(account.isBusy)
                    .accessibilityLabel("Add account")
                }
            }
            .padding(.horizontal, 4)
            .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
    }
}

/// Google's mark plus the one line it needs; used wherever sign-in is offered.
struct GoogleSignInButton: View {
    @Environment(AccountSession.self) private var account
    @Environment(\.signInReport) private var report

    var body: some View {
        Button { account.signInTapped(.google, report: report) } label: {
            ZStack {
                HStack(spacing: 10) {
                    Image("google").resizable().frame(width: 20, height: 20)
                    Text("Continue with Google")
                }
                .opacity(account.isBusy ? 0 : 1)
                if account.isBusy { Spinner(size: 18) }
            }
            .font(.headline)
            .frame(maxWidth: .infinity, minHeight: 26)
        }
        .buttonStyle(.secondary)
        .disabled(account.isBusy)
        .animation(Motion.fade, value: account.isBusy)
    }
}

/// GitHub's mark; the tint follows the button style.
struct GitHubSignInButton: View {
    @Environment(AccountSession.self) private var account
    @Environment(\.signInReport) private var report

    var body: some View {
        Button { account.signInTapped(.github, report: report) } label: {
            ZStack {
                HStack(spacing: 10) {
                    Image("github").resizable().renderingMode(.template).frame(width: 20, height: 20)
                    Text("Continue with GitHub")
                }
                .opacity(account.isBusy ? 0 : 1)
                if account.isBusy { Spinner(size: 18) }
            }
            .font(.headline)
            .frame(maxWidth: .infinity, minHeight: 26)
        }
        .buttonStyle(.secondary)
        .disabled(account.isBusy)
        .animation(Motion.fade, value: account.isBusy)
    }
}

/// The account's photo; its first letter on a tinted circle until (or unless) the photo loads.
struct AccountAvatar: View {
    let url: URL?
    var email: String?
    let size: CGFloat

    var body: some View {
        AsyncImage(url: url) { phase in
            if let image = phase.image {
                image.resizable().scaledToFill()
            } else {
                ZStack {
                    Circle().fill(Palette.bubbleUser)
                    if let letter = email?.first {
                        Text(String(letter).uppercased())
                            .font(.system(size: size * 0.42, weight: .semibold))
                            .foregroundStyle(Palette.text)
                    } else {
                        Image(systemName: "person.fill")
                            .font(.system(size: size * 0.42))
                            .foregroundStyle(Palette.tertiary)
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .accessibilityHidden(true)
    }
}
