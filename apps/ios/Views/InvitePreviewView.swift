import KithKit
import KithUI
import SwiftUI

/// The invite itself, one screen: who invited the person, to what, and what each part is good for. Signing in IS the
/// accept: the buttons start the sign-in, and the join continues from it. A preview that can't load never blocks that.
struct InvitePreviewView: View {
    let model: InvitePreviewModel
    /// Already signed in: one "Join" button instead of the sign-in buttons.
    let signedIn: Bool
    /// The demo shots force the Apple state; a real device asks the account.
    var showsApple: Bool?
    let join: () -> Void

    @State private var others = false

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                switch model.phase {
                case .loading:
                    placeholder
                case .loaded(let preview):
                    InviteHero(items: preview.items)
                    Text(preview.isMinimal ? "You're invited" : "\(Self.owner(of: preview)) invited you")
                        .font(.title2.weight(.semibold)).foregroundStyle(Palette.text).multilineTextAlignment(.center)
                    if let note = preview.note, !note.isEmpty {
                        noteBubble(note, owner: preview.isMinimal ? nil : Self.owner(of: preview))
                    }
                    VStack(alignment: .leading, spacing: 14) {
                        ForEach(preview.items) { InvitePreviewRow(item: $0) }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Text(InviteJoin.trustLine(owner: preview.isMinimal ? "the person who invited you" : Self.owner(of: preview)))
                        .font(.footnote).foregroundStyle(Palette.tertiary).multilineTextAlignment(.center)
                case .generic:
                    InviteHero(items: [])
                    Text("You're invited")
                        .font(.title2.weight(.semibold)).foregroundStyle(Palette.text).multilineTextAlignment(.center)
                case .problem(let problem):
                    InviteHero(items: [])
                    Text(Self.words(for: problem))
                        .font(.title3.weight(.semibold)).foregroundStyle(Palette.text).multilineTextAlignment(.center)
                    if problem == .network {
                        Button("Try again") { Task { await model.load() } }.buttonStyle(.primary)
                    } else {
                        Text(Self.askLine(owner: nil)).font(.subheadline).foregroundStyle(Palette.secondary).multilineTextAlignment(.center)
                    }
                }
            }
            .padding(24)
            .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(Palette.background)
        // The buttons stay in reach while the rows scroll above them.
        .safeAreaInset(edge: .bottom, spacing: 0) {
            switch model.phase {
            case .loaded(let preview): actions(owner: preview.isMinimal ? nil : Self.owner(of: preview))
            case .generic: actions(owner: nil)
            case .loading, .problem: EmptyView()
            }
        }
        .task { await model.load() }
    }

    /// The owner's note: their face at the bottom left, the bubble's corner next to it squared off.
    private func noteBubble(_ note: String, owner: String?) -> some View {
        HStack(alignment: .bottom, spacing: 8) {
            if let owner { PersonFace(name: owner, id: owner, size: 24) }
            Text(note).font(.subheadline).foregroundStyle(Palette.text)
                .padding(.horizontal, 14).padding(.vertical, 10)
                .background(Palette.surface, in: UnevenRoundedRectangle(topLeadingRadius: 18, bottomLeadingRadius: 5, bottomTrailingRadius: 18, topTrailingRadius: 18))
            Spacer(minLength: 0)
        }
    }

    /// The sign-in buttons and the line on what the owner sees; "Join" when the person is already signed in.
    private func actions(owner: String?) -> some View {
        VStack(spacing: 12) {
            if signedIn {
                Button("Join", action: join).buttonStyle(.primary)
            } else {
                InviteSignIn(others: $others, showsApple: showsApple)
            }
            Text("\(owner ?? "The person who invited you") sees your name and email. Kith never sees your password.")
                .font(.footnote).foregroundStyle(Palette.tertiary).multilineTextAlignment(.center)
        }
        .padding(.horizontal, 24).padding(.top, 12).padding(.bottom, 8)
        .frame(maxWidth: .infinity)
        .background(Palette.background)
    }

    /// The owner's name; never the computer's.
    static func owner(of preview: InvitePreview) -> String {
        preview.inviterName.isEmpty ? "The person who invited you" : preview.inviterName
    }

    static func askLine(owner: String?) -> String {
        "Ask \(owner ?? "the person who invited you") for a new invite"
    }

    static func words(for problem: InvitePreviewProblem) -> String {
        switch problem {
        case .expired: "This invite has expired"
        case .used: "This invite was already used"
        case .cancelled: "This invite was cancelled"
        case .invalid: "This invite link isn't valid"
        case .network: "Couldn't reach Kith. Check your connection and try again."
        }
    }

    /// Grey bars where the title and rows will be.
    private var placeholder: some View {
        VStack(spacing: 12) {
            ForEach(0..<3, id: \.self) { _ in
                RoundedRectangle(cornerRadius: 6).fill(Palette.surface).frame(height: 18)
            }
        }
        .padding(.top, 32)
        .accessibilityLabel("Loading the invitation")
    }
}

/// "Join with Apple" and a link to Google or GitHub; where Apple isn't offered, Google and GitHub show at once.
/// The buttons are the app's own sign-in buttons: the sheet moves on by itself when the account is signed in.
private struct InviteSignIn: View {
    @Binding var others: Bool
    let showsApple: Bool?
    @Environment(AccountSession.self) private var account

    private var offersApple: Bool { showsApple ?? account.showsAppleSignIn }

    var body: some View {
        VStack(spacing: 10) {
            if offersApple {
                Button { Task { await account.signIn(provider: .apple) } } label: {
                    ZStack {
                        HStack(spacing: 10) {
                            Image(systemName: "apple.logo").font(.system(size: 20))
                            Text("Join with Apple")
                        }
                        .opacity(account.isBusy ? 0 : 1)
                        if account.isBusy { Spinner(size: 18) }
                    }
                    .font(.headline)
                    .frame(maxWidth: .infinity, minHeight: 28)
                }
                .buttonStyle(.primary)
                .disabled(account.isBusy)
                if !others {
                    Button("Google or GitHub instead") { withAnimation(Motion.fade) { others = true } }
                        .font(.subheadline).foregroundStyle(Palette.secondary)
                }
            }
            if others || !offersApple {
                GoogleSignInButton()
                GitHubSignInButton()
            }
        }
    }
}

/// One agent or room the person was invited to: its face, name, tag and one line.
struct InvitePreviewRow: View {
    let item: InvitePreviewItem

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            PersonChatAgentFace(agent: item.id, name: item.name, size: 34, isGroup: item.kind == .room)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Text(item.name).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                    if item.kind == .room {
                        InviteChip("Group", outlined: true)
                    } else if let level = item.level {
                        InviteChip(level.label)
                    }
                }
                Text(item.suitableFor).font(.subheadline).foregroundStyle(Palette.secondary)
            }
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }
}

/// The invited things as overlapping faces: the first two agents (84 and 60 pt at full size), a group's plain face when
/// there is no agent. `scale` shrinks it for the wait screen.
struct InviteHero: View {
    let items: [InvitePreviewItem]
    var scale: CGFloat = 1

    private var faces: [InvitePreviewItem] {
        let agents = items.filter { $0.kind == .agent }
        return Array((agents.isEmpty ? items : agents).prefix(2))
    }

    var body: some View {
        HStack(alignment: .bottom, spacing: -14 * scale) {
            if faces.isEmpty {
                Image(systemName: "envelope.open.fill").font(.system(size: 30)).foregroundStyle(Palette.secondary)
            }
            ForEach(Array(faces.enumerated()), id: \.offset) { index, item in
                PersonChatAgentFace(agent: item.id, name: item.name, size: (index == 0 ? 84 : 60) * scale, isGroup: item.kind == .room)
                    .padding(3 * scale)
                    .background(Palette.background, in: Circle())
                    .zIndex(index == 0 ? 1 : 0)
            }
        }
        .padding(.top, 16)
        .accessibilityHidden(true)
    }
}
