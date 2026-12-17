import KithKit
import SwiftUI

/// The quote of a sent reply, above what was typed: a 2 pt rule and up to two muted lines, with who said it in groups
/// and rooms. The one quote look in the app (a bubble, a person chat, a late reply). A tap jumps to the original.
struct ReplyQuoteBlock: View {
    let quote: String
    /// Who wrote the quoted message; nil in a 1:1 chat or when the message is not loaded.
    var author: String?
    /// Takes the reader to the original; nil when it is not loaded (the block then does nothing).
    var jump: (() -> Void)?

    var body: some View {
        if let jump {
            Button(action: jump) { content }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("Quoted message"))
                .accessibilityHint(Text("Double tap to show it."))
        } else {
            content
        }
    }

    private var content: some View {
        HStack(spacing: 8) {
            RoundedRectangle(cornerRadius: 1).fill(Palette.faint).frame(width: 2)
            VStack(alignment: .leading, spacing: 2) {
                if let author { Text(author).kithText(.secondary).fontWeight(.semibold).foregroundStyle(Palette.muted).lineLimit(1) }
                Text(quote).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(2).multilineTextAlignment(.leading)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .contentShape(Rectangle())
    }
}

/// The card over the box while replying: who is quoted, the line and a cancel.
struct ReplyQuoteCard: View {
    let quote: String
    /// The author's name, or "You" for one's own message.
    let name: String
    /// The quoted message is one's own.
    var mine = false
    let cancel: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            HStack(alignment: .top, spacing: 8) {
                RoundedRectangle(cornerRadius: 1).fill(Palette.faint).frame(width: 2)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 4) {
                        Image(systemName: "arrowshape.turn.up.left").font(.system(size: 11, weight: .semibold)).foregroundStyle(Palette.muted)
                        Text(name).kithText(.secondary).fontWeight(.semibold).foregroundStyle(Palette.ink).lineLimit(1)
                    }
                    Text(quote).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(2).truncationMode(.tail)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            .accessibilityLabel(Text(Self.label(name: name, mine: mine)))
            Button(action: cancel) {
                Image(systemName: "xmark").font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.muted)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("Cancel reply"))
            // The hit area is 44 pt; the card keeps its own height.
            .padding(.vertical, -8)
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.leading, 10).padding(.trailing, 4).padding(.vertical, 8)
        .background(Palette.background, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Palette.line, lineWidth: 1))
    }

    /// "Replying to Ada", or "Replying to your message" for one's own.
    static func label(name: String, mine: Bool) -> String { mine ? "Replying to your message" : "Replying to \(name)" }
}
