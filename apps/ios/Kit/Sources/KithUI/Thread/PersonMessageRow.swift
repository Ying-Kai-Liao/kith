import KithKit
import SwiftUI

/// Another person's message in a group room (`them(...)` in the prototype): their face and name over a left-hand bubble,
/// with what they attached under it.
struct PersonMessageRow: View {
    let entry: Entry
    let person: PostingPerson
    let groupStart: Bool
    var reply: (() -> Void)?
    var makeTopic: (() -> Void)?
    /// Where the quote above the words came from, when the message is a reply and the original is known.
    var origin: ReplyOrigin?
    @State private var selecting = false
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let parts = ReplyQuote.split(entry.data.text ?? "")
        let hasText = !(entry.data.text ?? "").isEmpty
        VStack(alignment: .leading, spacing: 4) {
            if groupStart {
                HStack(spacing: 8) {
                    PersonFace(name: person.name, id: person.id, size: 24)
                    Text(person.name).kithText(.agentName).foregroundStyle(Palette.ink).lineLimit(1)
                }
                .accessibilityElement(children: .combine)
            }
            VStack(alignment: .leading, spacing: 4) {
                if hasText { bubble(quote: parts.quote, body: parts.body) }
                if let attachments = entry.data.attachments, !attachments.isEmpty {
                    AttachmentList(attachments: attachments, botId: entry.botId, leading: true)
                }
            }
            // Never Unsend: it is not the reader's to take back.
            .contextActions(reactions: model.reactionPick(entry)) {
                var items: [MenuItem] = []
                if let reply { items.append(MenuItem("Reply", icon: "arrowshape.turn.up.left", action: reply)) }
                if hasText {
                    items.append(MenuItem("Copy", icon: "square.on.square") { Pasteboard.copy(parts.body) })
                    items.append(MenuItem("Select Text", icon: "selection.pin.in.out") { selecting = true })
                }
                if let makeTopic { items.append(MenuItem("Make a topic from here", detail: "This and the replies after it", icon: "rectangle.stack", divider: true, action: makeTopic)) }
                return items
            }
            .kithSheet(isPresented: $selecting) { SelectTextSheet(text: parts.body) }
            HeldSendLine(entry: entry, marked: true, alignment: .leading)
            ReactionsRow(entry: entry)
            FollowUpChips(entry: entry)
            if entry.data.hiddenFrom?.isEmpty == false { HiddenMarker(entry: entry) }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.reactions)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, 40)
    }

    private func bubble(quote: String?, body: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if let quote {
                let jump: (() -> Void)? = origin?.entry.map { id in { model.focusEntry = BotStore.FocusEntry(chat: entry.botId, entry: id) } }
                ReplyQuoteBlock(quote: quote, author: origin?.author, jump: jump)
            }
            if !body.isEmpty {
                Text(body).kithText(.body).foregroundStyle(Palette.ink).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: KithRadius.card + 4, style: .continuous))
    }
}
