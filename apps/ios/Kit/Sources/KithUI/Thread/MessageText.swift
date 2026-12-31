import KithKit
import SwiftUI
import UIKit

// The words of a message, with what is drawn behind and under them: web links (`MessageLinks`) and the reader's own
// @Name (designer group-people, parts 13 and 14). Drawn by a `TextRenderer`, which leaves the text itself as it was for
// selection and VoiceOver.

/// The reader's own name: a rounded tint behind it.
struct YouTint: TextAttribute {}
/// A web link: a grey line under it.
struct LinkLine: TextAttribute {}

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
            for run in line where run[LinkLine.self] != nil {
                let bounds = run.typographicBounds
                context.fill(Path(CGRect(x: bounds.rect.minX, y: bounds.origin.y + 3, width: bounds.width, height: 1)), with: .color(Palette.muted))
            }
        }
    }
}

enum MessageText {
    /// A run of one style as `Text`, its links marked for the renderer.
    static func run(_ text: AttributedString, you: Bool = false) -> Text {
        var out: Text?
        for (link, range) in text.runs[\.link] {
            var piece = Text(AttributedString(text[range]))
            if link != nil { piece = piece.customAttribute(LinkLine()) }
            if you { piece = piece.customAttribute(YouTint()) }
            out = out.map { $0 + piece } ?? piece
        }
        return out ?? Text(verbatim: "")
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

/// Text that may hold links or the reader's name. Without either it is plain `Text`, drawn as before.
struct MarkedText: View {
    let text: Text
    let marked: Bool
    /// The words' colour: a link keeps it.
    var color: Color = Palette.ink

    var body: some View {
        if marked { text.textRenderer(MessageTextRenderer()).tint(color) } else { text }
    }
}

extension MarkedText {
    init(_ attributed: AttributedString, color: Color = Palette.ink) {
        let links = attributed.runs.contains { $0.link != nil }
        self.init(text: links ? MessageText.run(attributed) : Text(attributed), marked: links, color: color)
    }
}
