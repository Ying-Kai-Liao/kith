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
    /// The owner's agents to @; empty for the side that owns no agents, whose composer has no picker.
    var agents: [PersonChatAgentChoice] = []
    /// The + menu's one item, "Share an agent with Ben"; nil (the side that owns no agents) shows no +.
    var shareTitle: String?
    var onShare: () -> Void = {}
    /// The message being replied to: its author and line, with the way to drop it.
    var quote: Quote?
    let send: () -> Void

    struct Quote {
        var name: String
        var line: String
        var mine: Bool
        var cancel: () -> Void
    }

    private var suggestions: [PersonChatAgentChoice] { PersonChatMentions.suggestions(for: text, among: agents) }
    /// The quote goes out in the same message, so it counts against the limit too.
    private var remaining: Int { PersonChatStore.characterLimit - ReplyQuote.compose(quote: quote?.line, text: text).count }
    private var blank: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    private var canSend: Bool { !blank && remaining >= 0 }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if !suggestions.isEmpty { suggestionStrip }
            if let quote {
                ReplyQuoteCard(quote: quote.line, name: quote.name, mine: quote.mine, cancel: quote.cancel)
                    .padding(.horizontal, KithSpacing.gutter)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            box
        }
    }

    /// The @ button: the owner's agents, each inserting "@name".
    private var mentionMenu: some View {
        Menu {
            ForEach(agents) { choice in
                Button(choice.name) { text = PersonChatMentions.inserting(choice, into: text) }
            }
        } label: {
            Image(systemName: "at").font(.system(size: 17, weight: .semibold)).foregroundStyle(Palette.muted)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(Text("Mention an agent"))
    }

    /// The + menu: sharing an agent with this person.
    private var plusMenu: some View {
        Menu {
            Button(shareTitle ?? "", systemImage: "person.badge.plus", action: onShare)
        } label: {
            Image(systemName: "plus").font(.system(size: 17, weight: .semibold)).foregroundStyle(Palette.muted)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(Text("More"))
    }

    /// The agents the trailing "@arc" could mean, one tap each.
    private var suggestionStrip: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(suggestions) { choice in
                    Button { text = PersonChatMentions.inserting(choice, into: text) } label: {
                        HStack(spacing: 6) {
                            PersonChatAgentFace(agent: choice.agent, name: choice.name, size: 20)
                            Text(choice.name).kithText(.secondary).foregroundStyle(Palette.ink)
                        }
                        .padding(.horizontal, 10).frame(minHeight: 32)
                        .background(Palette.panel, in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, KithSpacing.gutter)
        }
    }

    private var box: some View {
        VStack(spacing: 0) {
            TextField(placeholder, text: $text, prompt: Text(placeholder).foregroundStyle(Palette.muted), axis: .vertical)
                .kithText(.body)
                .foregroundStyle(Palette.ink)
                .lineLimit(1...6)
                .padding(.vertical, 8)
                .padding(.horizontal, 12)
                .focused(focus)
            HStack(spacing: 4) {
                if shareTitle != nil { plusMenu }
                if !agents.isEmpty { mentionMenu }
                Spacer(minLength: 0)
                if remaining <= 200 {
                    Text(remaining < 0 ? "\(-remaining) over limit" : "\(remaining) left").kithText(.secondary)
                        .foregroundStyle(remaining < 0 ? Palette.danger : Palette.muted)
                        .padding(.trailing, 6)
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
            .padding(.bottom, !blank || shareTitle != nil || !agents.isEmpty ? 5 : 0)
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
