import KithKit
import SwiftUI

/// Words: paragraphs, bold, italic and one level of `-` bullets. A long text folds at the contract's `foldAt`
/// characters to its first lines and "more · N lines".
struct TextBlockView: View {
    let text: Blocks.TextBlock
    @State private var open = false

    private var fold: (shown: String, hidden: Int)? { BlockFormat.fold(text.md, at: Blocks.Limits.textBlockMdFoldAt) }
    private var isNote: Bool { text.style == .note }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Group {
                if let fold, !open { lines(fold.shown) } else { lines(text.md) }
            }
            if let fold {
                Button {
                    withAnimation(Motion.layout) { open.toggle() }
                } label: {
                    Text(open ? "Less" : "more · \(fold.hidden) line\(fold.hidden == 1 ? "" : "s")")
                        .font(.footnote.weight(.medium)).foregroundStyle(Palette.muted)
                        .frame(minHeight: BlockMetrics.tapTarget, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func lines(_ md: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(md.components(separatedBy: "\n").enumerated()), id: \.offset) { _, line in
                if line.hasPrefix("- ") {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("•").foregroundStyle(Palette.muted)
                        styled(String(line.dropFirst(2)))
                    }
                } else if !line.isEmpty {
                    styled(line)
                }
            }
        }
    }

    @ViewBuilder private func styled(_ line: String) -> some View {
        let attributed = (try? AttributedString(markdown: line, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
            ?? AttributedString(line)
        if isNote {
            Text(attributed).font(.footnote).foregroundStyle(Palette.muted)
        } else {
            Text(attributed).kithText(.body).foregroundStyle(Palette.ink)
        }
    }
}
