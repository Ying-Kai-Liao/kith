import KithKit
import SwiftUI

/// A person's face: their initial on the neutral disc the Crew rows use. Faded once they are removed.
public struct PersonFace: View {
    let name: String
    let id: String
    var size: CGFloat = 30
    var faded = false

    public init(name: String, id: String, size: CGFloat = 30, faded: Bool = false) {
        self.name = name
        self.id = id
        self.size = size
        self.faded = faded
    }

    public var body: some View {
        Text(PersonInitial.letter(name: name, id: id))
            .font(.system(size: size * 0.42, weight: .semibold, design: .rounded))
            .foregroundStyle(Palette.ink2)
            .frame(width: size, height: size)
            .background(Palette.panel, in: Circle())
            .overlay(Circle().strokeBorder(Palette.line, lineWidth: 1))
            .opacity(faded ? 0.5 : 1)
            .accessibilityHidden(true)
    }
}

/// The person-chat box. It shares the chat dock's glass look but not its code: `Composer` is tied to a bot (commands,
/// calls, attachments), and a person chat has text only, with no + and no mic.
struct PersonChatComposer: View {
    @Binding var text: String
    let placeholder: String
    var focus: FocusState<Bool>.Binding
    let send: () -> Void

    private var remaining: Int { PersonChatStore.characterLimit - text.count }
    private var blank: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    private var canSend: Bool { !blank && remaining >= 0 }

    var body: some View {
        HStack(alignment: .bottom, spacing: 4) {
            TextField(placeholder, text: $text, axis: .vertical)
                .kithText(.body)
                .foregroundStyle(Palette.ink)
                .lineLimit(1...6)
                .padding(.vertical, 8)
                .padding(.leading, 12)
                .focused(focus)
            if remaining <= 200 {
                Text("\(max(remaining, 0)) left").kithText(.secondary)
                    .foregroundStyle(remaining < 0 ? Palette.danger : Palette.muted)
                    .padding(.bottom, 14)
            }
            if !blank {
                Button(action: send) {
                    Image(systemName: "arrow.up").font(.system(size: 16, weight: .bold)).foregroundStyle(Palette.background)
                        .frame(width: 44, height: 44)
                        .background(Palette.ink, in: Circle())
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .disabled(!canSend)
                .opacity(canSend ? 1 : 0.4)
                .accessibilityLabel(Text("Send"))
            }
        }
        .padding(.horizontal, 5)
        .frame(minHeight: KithSize.chatBoxHeight)
        .kithGlassPill()
        .padding(.horizontal, KithSpacing.gutter)
    }
}

/// The bar that takes the composer's place once the contact is over: Undo for the one who removed, Delete for the other.
struct PersonChatEndedBar: View {
    let text: String
    let button: String
    var disabled = false
    let action: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Text(text).kithText(.body).foregroundStyle(Palette.secondary)
            Spacer(minLength: 8)
            Button(action: action) {
                Text(button).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.accent)
                    .padding(.horizontal, 6).frame(minHeight: 44)
            }
            .buttonStyle(.plain)
            .disabled(disabled)
        }
        .padding(.horizontal, KithSpacing.gutter)
        .frame(minHeight: KithSize.chatBoxHeight)
        .background(Palette.background)
    }
}
