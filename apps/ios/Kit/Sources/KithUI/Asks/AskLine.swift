import KithKit
import SwiftUI

private struct OpenAskKey: EnvironmentKey {
    nonisolated(unsafe) static let defaultValue: ((String) -> Void)? = nil
}

extension EnvironmentValues {
    /// Opens the ask sheet at an entry. Set where a chat hosts the sheet; nil elsewhere, where the card stays whole.
    var openAsk: ((String) -> Void)? {
        get { self[OpenAskKey.self] }
        set { self[OpenAskKey.self] = newValue }
    }
}

/// A pending permission in a chat as a slim line in the agent's colours, at its place in time:
/// "Command · Push share-sheet · Answer ›". A tap opens the sheet at this ask.
struct AskLine: View {
    let entry: Entry
    let tint: AgentTint
    let open: () -> Void

    var body: some View {
        let kind = AskQueue.kind(entry)
        let subject = entry.data.secret.map { $0.service.prefix(1).uppercased() + $0.service.dropFirst() } ?? entry.data.barTitle ?? entry.data.title ?? ""
        Button(action: open) {
            HStack(spacing: 8) {
                Image(systemName: kind.symbol)
                Text(subject.isEmpty ? kind.label : "\(kind.label) \u{00B7} \(subject)").lineLimit(1).truncationMode(.tail)
                Spacer(minLength: 8)
                HStack(spacing: 2) { Text("Answer").fontWeight(.semibold); Image(systemName: "chevron.right").font(.caption.weight(.semibold)) }
            }
            .kithText(.secondary).foregroundStyle(Palette.ink)
            .padding(.horizontal, 12)
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .background(tint.a.opacity(0.16), in: Capsule())
            .overlay(Capsule().strokeBorder(tint.a.opacity(0.35), lineWidth: 1))
            .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel("\(kind.label), \(subject), answer")
        .accessibilityHint("Opens the ask")
    }
}

/// A chat (or room) that hosts the ask sheet: the slim lines inside it open the sheet at their ask, for this chat's asks.
struct AskChatHost: ViewModifier {
    /// The chat whose asks the sheet holds; nil holds the computer's.
    let chat: String?
    @Environment(BotStore.self) private var model
    @State private var request: AskSheetRequest?

    func body(content: Content) -> some View {
        content
            .environment(\.openAsk, { entryId in request = AskSheetRequest(chat: chat, entryId: entryId) })
            .askSheet($request, sources: [FeedAskSource(store: model)])
            #if DEBUG
            // `-kithDemoScreens task-owner-open`: the same card, unfolded.
            .task {
                guard DemoScreens.name == "task-owner-open" else { return }
                try? await Task.sleep(for: .seconds(1.5))
                request = AskSheetRequest(chat: chat, entryId: nil)
            }
            #endif
    }
}

extension View {
    func askChatHost(chat: String?) -> some View { modifier(AskChatHost(chat: chat)) }
}

/// The ring on an agent's face in a chat's top bar, counting that agent's asks only. A tap opens the sheet; nothing
/// waiting draws nothing, and a host without the list counts from the chat's own entries.
struct ChatAskRing: View {
    let chat: String
    @Environment(BotStore.self) private var model
    @Environment(\.openAsk) private var openAsk

    var body: some View {
        let cards = AskQueue.cards(computers: [FeedAskSource(store: model).computer(chat: chat)])
        if !cards.isEmpty {
            ZStack {
                AskArcs(cards: cards, line: 2).padding(-5).allowsHitTesting(false)
                Color.clear.contentShape(Circle()).padding(-5).onTapGesture { openAsk?("") }
            }
            .overlay(alignment: .topTrailing) {
                CountBadge(cards.count, size: KithSize.countBadgeBoard).offset(x: 8, y: -8).allowsHitTesting(false)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(AskQueue.headline(cards.count))
            .accessibilityAddTraits(.isButton)
        }
    }
}
