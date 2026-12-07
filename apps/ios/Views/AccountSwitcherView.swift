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

/// Computers: the Macs this iPhone can use, the phones and browsers signed in to the account, and the account itself.
struct AccountSwitcherView: View {
    /// Pushed from the You page rather than opened as a sheet.
    var pushed = false
    @Environment(AppStore.self) private var app
    @Environment(AccountSession.self) private var account
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismissModal) private var dismissModal
    @Environment(\.dismiss) private var pop
    @State private var confirmSignOut = false
    @State private var addingAccount = false
    @State private var switching = false
    @State private var counts = ComputerCounts()

    /// The `computers` demo shows the signed-in page without a real session.
    private var signedIn: Bool {
        #if DEBUG
        if DemoScreens.isComputers { return true }
        #endif
        return account.isSignedIn
    }

    var body: some View {
        ScrollViewReader { proxy in
            page.task {
                #if DEBUG
                // The scrolled shot shows Account, Switch account and Sign out, below the first screen.
                if DemoScreens.name == "computers-bottom" {
                    try? await Task.sleep(for: .seconds(1))
                    proxy.scrollTo("signOut", anchor: .bottom)
                }
                #endif
            }
        }
    }

    private var page: some View {
        PageScroll {
            IdentityHeader(name: "Computers") {
                TileIcon(systemName: "display").frame(width: 32, height: 32)
            } context: {
                PageContextLine(counts.line)
            }

            YourDevicesSection(signedIn: signedIn, counts: $counts)

            // A build without accounts has nothing to sign in to.
            if signedIn || account.isConfigured {
                PageSection("Account") {
                    PageGrid {
                        if signedIn {
                            PageRow(title: signInTitle, subtitle: account.email ?? "Private relay address") { TileIcon(systemName: "lock") }
                            if account.supportsMultipleAccounts || account.accounts.count > 1 || DemoScreens.active {
                                PageRow(title: "Switch account", subtitle: "", trailing: .chevron, open: { withAnimation(Motion.layout) { switching.toggle() } }) {
                                    TileIcon(systemName: "arrow.triangle.2.circlepath")
                                }
                            }
                        } else {
                            PageRow(title: "Not signed in", subtitle: "Sign in to keep one crew on every Mac", shorter: ["Keep one crew on every Mac", "One crew on every Mac"]) { TileIcon(systemName: "lock.open") }
                        }
                    }
                    if signedIn, switching {
                        switcher.padding(.top, 4)
                        if addingAccount { SignInButtons().transition(.opacity.combined(with: .move(edge: .top))) }
                    } else if !signedIn, account.isConfigured {
                        SignInButtons()
                    }
                }

                if signedIn {
                    Button { confirmSignOut = true } label: {
                        Text("Sign out").font(.body.weight(.medium)).foregroundStyle(Palette.danger)
                            .frame(maxWidth: .infinity, minHeight: 46)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(PageRowPressStyle())
                    .disabled(account.isBusy)
                    .id("signOut")
                }
            }

            if let message = account.errorMessage { PageErrorLine(message) }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            if pushed {
                ScreenHeader { BackButton { pop() } } title: { EmptyView() } trailing: {
                    if account.isBusy { ThinkingOrb(state: .connecting, size: 20).accessibilityLabel("Signing in") }
                }
                .background(Palette.background)
            } else {
                // A bar of its own, so scrolled rows end under it instead of drawing beneath the close button.
                HStack {
                    Spacer(minLength: 0)
                    IconButton("Close", systemImage: "xmark") { dismissModal() }
                        .keyboardShortcut(.cancelAction)
                }
                .padding(8)
                .background(Palette.background)
            }
        }
        .animation(Motion.fade, value: account.isBusy)
        .animation(Motion.layout, value: account.userID)
        .animation(Motion.fade, value: account.errorMessage)
        .onChange(of: account.userID) { _, _ in withAnimation(Motion.layout) { addingAccount = false; switching = false } }
        .hidesSystemNavigationBar()
        .refreshable { await accounts.refreshCloud() }
        .task { await accounts.refreshCloud() }
        // One dialog even on a double tap: it is a single bool.
        .kithDialog("Sign out of \(account.email ?? "this account")?", isPresented: $confirmSignOut,
                      message: "This iPhone forgets the account's computers. Your bots stay on them.") { // pronoun-ok: about bots, agents or things
            [DialogAction("Sign out", destructive: true) { Task { await app.signOut() } }]
        }
    }

    /// "Signed in with Apple", from the account's sign-in provider; "Signed in" when it has none.
    private var signInTitle: String {
        #if DEBUG
        if DemoScreens.isComputers { return "Signed in with Apple" }
        #endif
        return account.signInProvider.map { "Signed in with \($0)" } ?? "Signed in"
    }

    /// Every account on this iPhone as a face; tap one to switch, + to add another.
    private var switcher: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 14) {
                ForEach(account.accounts) { item in
                    let current = item.id == account.userID
                    Button { Task { await account.switchAccount(item) } } label: {
                        AccountAvatar(url: item.avatarURL, email: item.email, size: 44)
                            .padding(3)
                            .overlay(Circle().strokeBorder(current ? Palette.accent : .clear, lineWidth: 2))
                    }
                    .buttonStyle(PressScale())
                    .disabled(account.isBusy || current)
                    .accessibilityLabel(item.email)
                    .accessibilityAddTraits(current ? .isSelected : [])
                }
                if account.supportsMultipleAccounts {
                    Button { withAnimation(Motion.layout) { addingAccount.toggle() } } label: {
                        Image(systemName: "plus")
                            .font(.system(size: 18, weight: .medium))
                            .foregroundStyle(Palette.secondary)
                            .frame(width: 50, height: 50)
                            .background(Palette.bubbleAgent, in: Circle())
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

    var body: some View {
        Button { Task { await account.signIn() } } label: {
            ZStack {
                HStack(spacing: 10) {
                    Image("google").resizable().frame(width: 20, height: 20)
                    Text("Continue with Google")
                }
                .opacity(account.isBusy ? 0 : 1)
                if account.isBusy { Spinner(size: 18) }
            }
            .font(.headline)
            .frame(maxWidth: .infinity, minHeight: 50)
        }
        .buttonStyle(.secondary)
        .disabled(account.isBusy)
        .animation(Motion.fade, value: account.isBusy)
    }
}

/// GitHub's mark; the tint follows the button style.
struct GitHubSignInButton: View {
    @Environment(AccountSession.self) private var account

    var body: some View {
        Button { Task { await account.signIn(provider: .github) } } label: {
            ZStack {
                HStack(spacing: 10) {
                    Image("github").resizable().renderingMode(.template).frame(width: 20, height: 20)
                    Text("Continue with GitHub")
                }
                .opacity(account.isBusy ? 0 : 1)
                if account.isBusy { Spinner(size: 18) }
            }
            .font(.headline)
            .frame(maxWidth: .infinity, minHeight: 50)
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
