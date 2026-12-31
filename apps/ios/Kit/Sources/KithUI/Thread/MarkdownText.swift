import KithKit
import SwiftUI

/// The iPhone's Markdown renderer for messages (`MarkdownBlocks`: tables, rules, nested lists
/// too); inline styling comes from `AttributedString(markdown:)`.
/// Equatable so a reply that didn't change skips its body.
public struct MarkdownText: View, Equatable {
    let source: String
    /// False while the reply is still being written (see `MarkdownCache`).
    let cached: Bool

    public init(_ source: String, cached: Bool = true) {
        self.source = source
        self.cached = cached
    }

    public var body: some View {
        let blocks = MarkdownCache.blocks(source, cached: cached)
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                MarkdownBlock(block: block, cached: cached)
            }
        }
        .textSelection(.enabled)
    }

    /// Inline code gets a soft tint. Links keep the text's colour; `MarkedText` draws the line under them.
    static func inline(_ s: String, cached: Bool = true) -> AttributedString {
        MarkdownCache.inline(s, cached: cached, parse: parseInline)
    }

    private static func parseInline(_ s: String) -> AttributedString {
        guard var text = try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
        else { return AttributedString(s) }
        link(&text, source: s)
        for run in text.runs where run.inlinePresentationIntent?.contains(.code) == true {
            text[run.range].backgroundColor = Palette.text.opacity(0.08)
        }
        return text
    }
}

extension MarkdownText {
    /// Only web and written mail links stay (`MessageLinks`), never behind words nobody can see. An address written bare,
    /// which the parser may link by rules of its own, is linked by the rule the person's messages follow.
    static func link(_ text: inout AttributedString, source: String) {
        for (url, range) in Array(text.runs[\.link]) {
            guard let url else { continue }
            let label = String(text[range].characters)
            let start = label.lowercased()
            // A mail address the parser linked itself reads like one written as its own words: only the source tells.
            let bare = start.hasPrefix("http://") || start.hasPrefix("https://") || start.hasPrefix("www.") || start.hasPrefix("mailto:")
                || (url.absoluteString.lowercased() == "mailto:" + start && !source.contains("[\(label)]("))
            if bare || !MessageLinks.allowed(url, label: label) { text[range].link = nil }
        }
        let plain = String(text.characters)
        for found in MessageLinks.find(plain) {
            let scalars = plain.unicodeScalars
            let lower = text.unicodeScalars.index(text.startIndex, offsetBy: scalars.distance(from: scalars.startIndex, to: found.range.lowerBound))
            let range = lower ..< text.unicodeScalars.index(lower, offsetBy: found.text.unicodeScalars.count)
            // A loop, not `contains`: a closure here would be main-actor bound in a function any thread may call.
            var taken = false
            for run in text[range].runs where run.link != nil || run.inlinePresentationIntent?.contains(.code) == true { taken = true }
            guard !taken else { continue }
            text[range].link = found.url
        }
    }
}

/// One block of a reply.
private struct MarkdownBlock: View {
    let block: MarkdownBlocks.Block
    let cached: Bool

    @ViewBuilder var body: some View {
        switch block {
        case let .paragraph(t):
            MarkedText(MarkdownText.inline(t, cached: cached), color: Palette.text)
                .font(.body)
                .foregroundStyle(Palette.text)
        case let .heading(t, level):
            MarkedText(MarkdownText.inline(t, cached: cached), color: Palette.text)
                .font(level == 1 ? .title3.bold() : level == 2 ? .headline : .subheadline.bold())
                .foregroundStyle(Palette.text)
        case let .bullet(t, marker, depth):
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(marker).foregroundStyle(Palette.secondary).monospacedDigit()
                MarkedText(MarkdownText.inline(t, cached: cached), color: Palette.text).foregroundStyle(Palette.text)
            }
            .font(.body)
            .padding(.leading, CGFloat(depth) * 16)
        case .rule:
            Rectangle().fill(Palette.border).frame(height: 1).padding(.vertical, 4)
        case let .table(header, rows):
            MarkdownTable(header: header, rows: rows, cached: cached)
        case let .quote(t):
            MarkedText(MarkdownText.inline(t, cached: cached), color: Palette.secondary)
                .font(.body)
                .foregroundStyle(Palette.secondary)
                .padding(.leading, 10)
                .overlay(alignment: .leading) { Rectangle().fill(Palette.border).frame(width: 3) }
        case let .code(t, language, closed):
            // A fence still streaming stays code until it closes.
            if closed, language.trimmingCharacters(in: .whitespaces).lowercased() == "mermaid" {
                MermaidBlock(source: t)
            } else {
                CodeBlock(text: t)
            }
        }
    }
}

/// A fenced code block; wide lines scroll sideways.
struct CodeBlock: View {
    let text: String

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Text(text)
                .font(.system(.footnote, design: .monospaced))
                .foregroundStyle(Palette.text)
                .padding(10)
        }
        .background(Palette.codeBackground, in: RoundedRectangle(cornerRadius: 8))
    }
}

/// A Markdown table: a bold header and hairlines between rows, scrolling sideways when wide.
private struct MarkdownTable: View {
    let header: [String]
    let rows: [[String]]
    let cached: Bool

    var body: some View {
        let columns = max(header.count, rows.map(\.count).max() ?? 0)
        ScrollView(.horizontal, showsIndicators: false) {
            Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 7) {
                GridRow {
                    ForEach(0 ..< columns, id: \.self) { i in
                        MarkedText(MarkdownText.inline(i < header.count ? header[i] : "", cached: cached), color: Palette.text).fontWeight(.semibold)
                    }
                }
                ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                    Rectangle().fill(Palette.border).frame(height: 1).gridCellUnsizedAxes(.horizontal)
                    GridRow {
                        ForEach(0 ..< columns, id: \.self) { i in
                            MarkedText(MarkdownText.inline(i < row.count ? row[i] : "", cached: cached), color: Palette.text)
                        }
                    }
                }
            }
            .font(.body)
            .foregroundStyle(Palette.text)
            .fixedSize()
            .padding(.vertical, 2)
        }
    }
}
