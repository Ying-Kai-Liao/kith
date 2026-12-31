import KithKit
import SwiftUI
import UIKit

// The words of a message, with web links underlined (`MessageLinks`) and the reader's own @Name tinted (designer
// group-people, parts 13 and 14). A link's line is the text's own; only the tint needs a `TextRenderer`, which leaves the
// text itself as it was for VoiceOver.

/// The reader's own name: a rounded tint behind it.
struct YouTint: TextAttribute {}

struct MessageTextRenderer: TextRenderer {
    /// How far the tint reaches past the name.
    static let outset = CGSize(width: 3, height: 1)

    var displayPadding: EdgeInsets { EdgeInsets(top: 2, leading: Self.outset.width, bottom: 4, trailing: Self.outset.width) }

    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        for line in layout {
            // One piece per name and line: a name's runs (two scripts make two) join, a wrapped name gets two pieces.
            var piece = CGRect.null
            func tint(_ context: inout GraphicsContext) {
                guard !piece.isNull else { return }
                let back = piece.insetBy(dx: -Self.outset.width, dy: -Self.outset.height)
                context.fill(Path(roundedRect: back, cornerRadius: 6, style: .continuous), with: .color(Palette.ink.opacity(0.09)))
                piece = .null
            }
            for run in line {
                if run[YouTint.self] != nil { piece = piece.union(run.typographicBounds.rect) } else { tint(&context) }
            }
            tint(&context)
            context.draw(line)
        }
    }
}

enum MessageText {
    /// `text` with a grey line under each link. Not a renderer: under one, a link in a reply did not take its tap.
    static func underlined(_ text: AttributedString) -> AttributedString {
        var out = text
        for (link, range) in text.runs[\.link] where link != nil {
            out[range].underlineStyle = Text.LineStyle(pattern: .solid, color: Palette.muted)
        }
        return out
    }

    /// A run of one style as `Text`, marked for the renderer when it is the reader's name.
    static func run(_ text: AttributedString, you: Bool = false) -> Text {
        let plain = Text(underlined(text))
        return you ? plain.customAttribute(YouTint()) : plain
    }

    /// Copy link and Open link for a message's long press, above its own items. Only web addresses, shown as typed.
    @MainActor static func linkItems(_ text: String) -> [MenuItem] {
        var seen = Set<URL>()
        let links = MessageLinks.find(text).filter { seen.insert($0.url).inserted }
        return links.flatMap { link in
            let which = links.count > 1 ? link.text : nil
            return [MenuItem("Copy link", detail: which, icon: "link") { Pasteboard.copy(link.text) },
                    MenuItem("Open link", detail: which, icon: "safari") { UIApplication.shared.open(link.url) }]
        }
    }

    /// `items` with the message's link actions on top.
    @MainActor static func menu(_ text: String, _ items: [MenuItem]) -> [MenuItem] {
        let links = linkItems(text)
        var rest = items
        if !links.isEmpty, !rest.isEmpty { rest[0].divider = true }
        return links + rest
    }
}

/// Text that may hold links or the reader's name. Without the name it is plain `Text`, drawn as before.
struct MarkedText: View {
    let text: Text
    /// The reader's name is in it.
    let tinted: Bool
    /// The words' colour: a link keeps it.
    var color: Color = Palette.ink

    var body: some View {
        // A selectable `Text` skips its renderer on iOS, so a tinted one opts out; the message's menu has Select Text.
        if tinted { text.textRenderer(MessageTextRenderer()).tint(color).textSelection(.disabled) } else { text.tint(color) }
    }
}

extension MarkedText {
    init(_ attributed: AttributedString, color: Color = Palette.ink) {
        self.init(text: Text(MessageText.underlined(attributed)), tinted: false, color: color)
    }
}
