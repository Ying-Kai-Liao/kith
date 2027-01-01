import KithKit
import SwiftUI

/// The one card of the whole delete: the question, the wait, and what came of it. It is `kithDialog`'s card with a part
/// between the message and the buttons, and it stays up while the delete runs.
public struct DeleteAccountCard: View {
    let phase: AccountDeletion.Phase
    let delete: () -> Void
    let close: () -> Void

    public init(phase: AccountDeletion.Phase, delete: @escaping () -> Void, close: @escaping () -> Void) {
        self.phase = phase
        self.delete = delete
        self.close = close
    }

    public var body: some View {
        ZStack {
            Color.black.opacity(0.35).ignoresSafeArea()
                // Tapping outside is Cancel, and does nothing while it runs or once it is done.
                .onTapGesture { if cancels { close() } }
            VStack(spacing: 16) {
                VStack(spacing: 6) {
                    Text(title).font(.headline).foregroundStyle(Palette.text)
                    if let message {
                        Text(message).font(.subheadline).foregroundStyle(Palette.secondary)
                    }
                }
                .multilineTextAlignment(.center)
                if case .ask(let question) = phase {
                    // A card taller than the screen scrolls its middle; the title and the buttons stay.
                    ViewThatFits(in: .vertical) {
                        parts(question)
                        ScrollView { parts(question) }
                    }
                }
                buttons
            }
            .padding(EdgeInsets(top: 20, leading: 18, bottom: 18, trailing: 18))
            .frame(maxWidth: 320)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
            .shadow(color: .black.opacity(0.25), radius: 24, y: 10)
            .padding(24)
        }
        .accessibilityAddTraits(.isModal)
    }

    private var title: String {
        switch phase {
        case .ask: "Delete your Kith account?"
        case .busy: "Deleting your account…"
        case .failed, .unsure, .done: "Delete account"
        }
    }

    private var message: String? {
        switch phase {
        case .ask: "This can’t be undone."
        case .busy: "Keep Kith open."
        case .failed(let text), .unsure(let text), .done(let text): text
        }
    }

    private var cancels: Bool {
        switch phase {
        case .ask, .failed, .unsure: true
        case .busy, .done: false
        }
    }

    private func parts(_ question: DeleteQuestion) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                heading("What goes")
                ForEach(question.goes, id: \.self) { line($0) }
                if let loses = question.loses {
                    if !loses.faces.isEmpty {
                        HStack(spacing: -8) {
                            ForEach(loses.faces) { face in
                                PersonFace(name: face.name, id: face.id, size: 28)
                                    .overlay(Circle().stroke(Palette.bubbleAgent, lineWidth: 2))
                            }
                        }
                        .accessibilityHidden(true)
                    }
                    line(loses.text)
                }
            }
            VStack(alignment: .leading, spacing: 6) {
                heading("What stays")
                ForEach(question.stays, id: \.self) { line($0) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func heading(_ text: String) -> some View {
        Text(text).font(.footnote.weight(.semibold)).foregroundStyle(Palette.secondary).accessibilityAddTraits(.isHeader)
    }

    private func line(_ text: String) -> some View {
        Text(text).font(.subheadline).foregroundStyle(Palette.text).fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private var buttons: some View {
        VStack(spacing: 8) {
            switch phase {
            case .ask:
                button("Delete account", destructive: true, prominent: true, action: delete)
                button("Cancel", action: close)
            case .busy:
                ProgressView().tint(Palette.text).frame(height: 44).accessibilityLabel("Deleting your account")
            case .failed:
                button("Try again", prominent: true, action: delete)
                button("Cancel", action: close)
            case .unsure:
                button("Try again", prominent: true, action: delete)
                button("Close", action: close)
            case .done:
                button("Done", prominent: true, action: close)
            }
        }
    }

    private func button(_ title: String, destructive: Bool = false, prominent: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) { Text(title).frame(maxWidth: .infinity) }
            .buttonStyle(DialogButtonStyle(destructive: destructive, prominent: prominent))
    }
}
