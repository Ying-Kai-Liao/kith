import KithKit
import SwiftUI

/// Another person's message in a group room: their face beside the first message of a run, the name and time on one
/// line, a left-hand bubble, and what they attached under it (designer group-people).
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
        let face = model.face(person.id, name: person.name, in: entry.botId, sky: person.sky)
        HStack(alignment: .top, spacing: 8) {
            // Later messages of a run keep the face's column empty.
            if groupStart {
                PersonFaceButton(face: face, room: entry.botId, size: 36)
            } else {
                Color.clear.frame(width: 36, height: 0)
            }
            column(face: face, hasText: hasText, parts: parts)
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.reactions)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, 24)
    }

    private func column(face: RoomFace, hasText: Bool, parts: (quote: String?, body: String)) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            if groupStart {
                HStack(alignment: .firstTextBaseline, spacing: 7) {
                    Text(person.name).font(KithFonts.inter(15, semibold: true, relativeTo: .subheadline))
                        .foregroundStyle(Palette.ink).lineLimit(1)
                    Text(entry.date, style: .time)
                        .font(KithFonts.inter(12, relativeTo: .caption)).foregroundStyle(Palette.muted)
                        .fixedSize()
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
                return MessageText.menu(parts.body, items)
            }
            .kithSheet(isPresented: $selecting) { SelectTextSheet(text: parts.body) }
            HeldSendLine(entry: entry, marked: true, alignment: .leading)
            ReactionsRow(entry: entry)
            FollowUpChips(entry: entry)
            if entry.data.hiddenFrom?.isEmpty == false { HiddenMarker(entry: entry) }
        }
    }

    private func bubble(quote: String?, body: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if let quote {
                let jump: (() -> Void)? = origin?.entry.map { id in { model.focusEntry = BotStore.FocusEntry(chat: entry.botId, entry: id) } }
                ReplyQuoteBlock(quote: quote, author: origin?.author, jump: jump)
            }
            if !body.isEmpty {
                MentionText(text: body, room: entry.botId).kithText(.body).foregroundStyle(Palette.ink).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: KithRadius.card + 4, style: .continuous))
    }
}
