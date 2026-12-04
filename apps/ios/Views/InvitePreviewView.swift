import KithKit
import KithUI
import SwiftUI

/// The invite itself, one screen: who invited the person, to what, and what each part is good for. Signing in IS the
/// accept: the buttons start the sign-in, and the join continues from it. A preview that can't load never blocks that.
struct InvitePreviewView: View {
    let model: InvitePreviewModel
    /// Already signed in: one "Join" button instead of the sign-in buttons.
    let signedIn: Bool
    let join: () -> Void

    @State private var others = false

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                switch model.phase {
                case .loading:
                    placeholder
                case .loaded(let preview):
                    hero(preview.items)
                    Text(preview.isMinimal ? "You're invited" : "\(Self.owner(of: preview)) invited you")
                        .font(.title2.weight(.semibold)).foregroundStyle(Palette.text).multilineTextAlignment(.center)
                    if let note = preview.note, !note.isEmpty {
                        Text(note).font(.subheadline).foregroundStyle(Palette.text)
                            .padding(.horizontal, 14).padding(.vertical, 10)
                            .background(Palette.surface, in: RoundedRectangle(cornerRadius: 16))
                    }
                    VStack(alignment: .leading, spacing: 14) {
                        ForEach(preview.items) { InvitePreviewRow(item: $0) }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    actions(owner: preview.isMinimal ? nil : Self.owner(of: preview))
                case .generic:
                    hero([])
                    Text("You're invited")
                        .font(.title2.weight(.semibold)).foregroundStyle(Palette.text).multilineTextAlignment(.center)
                    actions(owner: nil)
                case .problem(let problem):
                    hero([])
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
        .task { await model.load() }
    }

    /// The sign-in buttons and the line on what the owner sees; "Join" when the person is already signed in.
    private func actions(owner: String?) -> some View {
        VStack(spacing: 12) {
            if signedIn {
                Button("Join", action: join).buttonStyle(.primary)
            } else {
                InviteSignIn(others: $others)
            }
            Text("\(owner ?? "The person who invited you") sees your name and email. Kith never sees your password.")
                .font(.footnote).foregroundStyle(Palette.tertiary).multilineTextAlignment(.center)
        }
        .padding(.top, 4)
    }

    /// The invited things as overlapping faces.
    private func hero(_ items: [InvitePreviewItem]) -> some View {
        HStack(spacing: -10) {
            if items.isEmpty {
                Image(systemName: "envelope.open.fill").font(.system(size: 30)).foregroundStyle(Palette.secondary)
            }
            ForEach(Array(items.prefix(3).enumerated()), id: \.offset) { _, item in
                Text(String(item.name.prefix(1)).uppercased())
                    .font(.headline).foregroundStyle(Palette.text)
                    .frame(width: 52, height: 52)
                    .background(Palette.surface, in: Circle())
                    .overlay(Circle().stroke(Palette.background, lineWidth: 3))
            }
        }
        .padding(.top, 16)
        .accessibilityHidden(true)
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
    @Environment(AccountSession.self) private var account

    var body: some View {
        VStack(spacing: 10) {
            if account.showsAppleSignIn {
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
                    .frame(maxWidth: .infinity, minHeight: 50)
                }
                .buttonStyle(.primary)
                .disabled(account.isBusy)
                if !others {
                    Button("Google or GitHub instead") { withAnimation(Motion.fade) { others = true } }
                        .font(.subheadline).foregroundStyle(Palette.secondary)
                }
            }
            if others || !account.showsAppleSignIn {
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
            Image(systemName: item.kind == .agent ? "sparkles" : "person.2.fill")
                .frame(width: 28).foregroundStyle(Palette.secondary)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Text(item.name).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                    Text(tag).font(.caption).foregroundStyle(Palette.secondary)
                }
                Text(item.suitableFor).font(.subheadline).foregroundStyle(Palette.secondary)
            }
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }

    private var tag: String {
        item.kind == .room ? "Group" : item.level?.label ?? ""
    }
}
