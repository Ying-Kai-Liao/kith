import Foundation

/// A Claude artifact an agent pointed at in a reply. The app never fetches claude.ai: the title is the markdown label
/// the agent wrote, else "A page", and the slug is never shown.
public struct ArtifactLink: Hashable, Sendable, Identifiable {
    public let slug: String
    public let url: URL
    public let title: String
    public var id: String { slug }

    public static let fallbackTitle = "A page"

    public init(slug: String, url: URL, title: String) {
        self.slug = slug
        self.url = url
        self.title = title
    }
}

/// Finds artifact links in an agent's text and rewrites the text around the cards that stand in for them.
public enum ArtifactLinks {
    /// What a reply becomes: the cards (one per slug, in order of appearance) and the text to draw above them.
    public struct Result: Equatable, Sendable {
        public let links: [ArtifactLink]
        public let text: String
    }

    /// A page file an agent shared: by its name, not its content.
    public static func isHTMLFile(_ name: String) -> Bool {
        let lower = name.lowercased()
        return lower.hasSuffix(".html") || lower.hasSuffix(".htm")
    }

    /// A markdown note an agent shared: the page host reads it like a page.
    public static func isMarkdownFile(_ name: String) -> Bool {
        let lower = name.lowercased()
        return lower.hasSuffix(".md") || lower.hasSuffix(".markdown")
    }

    /// A file the page reader opens: html or markdown.
    public static func isPageFile(_ name: String) -> Bool { isHTMLFile(name) || isMarkdownFile(name) }

    /// The file name without its page extension (.html, .htm, .md, .markdown), for the card's title.
    public static func pageTitle(fileName: String) -> String {
        let lower = fileName.lowercased()
        guard let ext = [".html", ".htm", ".markdown", ".md"].first(where: lower.hasSuffix) else { return fileName }
        let stem = String(fileName.dropLast(ext.count))
        return stem.isEmpty ? fileName : stem
    }

    /// The text of a reply with its artifact links found and rewritten. `complete` is false while the reply is still
    /// streaming: a bare URL that touches the end of the text may still be growing, so it waits for the next chunk.
    public static func process(_ text: String, complete: Bool) -> Result {
        // Nearly every reply has no artifact link; skip the scan.
        guard text.contains("claude.ai") else { return Result(links: [], text: text) }
        var links: [ArtifactLink] = []
        var seen = Set<String>()
        var labels: [String: String] = [:]
        func add(_ slug: String, _ url: URL, label: String?) {
            if let label, !label.isEmpty, labels[slug] == nil { labels[slug] = label }
            if seen.insert(slug).inserted { links.append(ArtifactLink(slug: slug, url: url, title: label.flatMap { $0.isEmpty ? nil : $0 } ?? ArtifactLink.fallbackTitle)) }
        }

        // First pass over each line collects the cards; a label found later still names an earlier bare URL's card.
        let lines = text.components(separatedBy: "\n")
        var inFence = false
        var plans: [LinePlan] = []
        for (index, line) in lines.enumerated() {
            if line.trimmingCharacters(in: .whitespaces).hasPrefix("```") {
                inFence.toggle()
                plans.append(LinePlan(line: line, bare: [], onlyURL: false))
                continue
            }
            if inFence { plans.append(LinePlan(line: line, bare: [], onlyURL: false)); continue }
            let isLast = index == lines.count - 1
            plans.append(scan(line, endsText: isLast && !complete, add: add))
        }

        guard !links.isEmpty else { return Result(links: [], text: text) }
        // Titles settle after the whole text is read, so a bare URL and a later labelled link share one card.
        links = links.map { ArtifactLink(slug: $0.slug, url: $0.url, title: labels[$0.slug] ?? ArtifactLink.fallbackTitle) }

        var out: [String] = []
        for plan in plans {
            if plan.onlyURL { continue }
            var line = plan.line
            for match in plan.bare.reversed() {
                let title = labels[match.slug] ?? ArtifactLink.fallbackTitle
                line.replaceSubrange(match.range, with: title)
            }
            out.append(line)
        }
        return Result(links: links, text: tidy(out.joined(separator: "\n")))
    }

    // MARK: - Scanning

    private struct BareMatch { let range: Range<String.Index>; let slug: String }
    private struct LinePlan { var line: String; var bare: [BareMatch]; var onlyURL: Bool }

    private static let markdownLink = try! NSRegularExpression(pattern: #"\[([^\]\n]*)\]\(\s*<?([^)\s>]+)>?[^)]*\)"#)
    private static let bareURL = try! NSRegularExpression(pattern: #"<?https?://(?:www\.)?claude\.ai/(?:artifact|public/artifacts)/([A-Za-z0-9_-]+)[^\s<>)\]]*>?"#, options: .caseInsensitive)

    private static func scan(_ line: String, endsText: Bool, add: (String, URL, String?) -> Void) -> LinePlan {
        guard line.contains("claude.ai") else { return LinePlan(line: line, bare: [], onlyURL: false) }
        let whole = NSRange(line.startIndex..., in: line)
        var covered: [NSRange] = []
        for match in markdownLink.matches(in: line, range: whole) {
            covered.append(match.range)
            guard let urlRange = Range(match.range(at: 2), in: line), let slugged = slug(of: String(line[urlRange])) else { continue }
            let label = Range(match.range(at: 1), in: line).map { String(line[$0]).trimmingCharacters(in: .whitespaces) }
            add(slugged.slug, slugged.url, label)
        }
        var bare: [BareMatch] = []
        for match in bareURL.matches(in: line, range: whole) {
            if covered.contains(where: { NSIntersectionRange($0, match.range).length > 0 }) { continue }
            guard let range = Range(match.range, in: line) else { continue }
            var text = String(line[range])
            // Sentence punctuation after a link is not part of it.
            while let last = text.last, ".,;:!?".contains(last) { text.removeLast() }
            let end = line.index(range.lowerBound, offsetBy: text.count)
            let trimmed = range.lowerBound..<end
            // A URL that ends the streaming text may be cut short: wait for more.
            if endsText, end == line.endIndex { continue }
            guard let found = slug(of: text.trimmingCharacters(in: CharacterSet(charactersIn: "<>"))) else { continue }
            add(found.slug, found.url, nil)
            bare.append(BareMatch(range: trimmed, slug: found.slug))
        }
        let onlyURL = bare.count == 1 && covered.isEmpty && isLabelOnly(line, removing: bare[0].range)
        return LinePlan(line: line, bare: bare, onlyURL: onlyURL)
    }

    /// "Page: <url>", "- <url>", "**Page:** <url>": a line that is only the link and a short label for it.
    private static func isLabelOnly(_ line: String, removing range: Range<String.Index>) -> Bool {
        var rest = line
        rest.removeSubrange(range)
        let stripped = rest.trimmingCharacters(in: CharacterSet(charactersIn: " \t-*>•_"))
        if stripped.isEmpty { return true }
        guard stripped.hasSuffix(":") || stripped.hasSuffix(":**") else { return false }
        return stripped.split(whereSeparator: { $0 == " " }).count <= 4
    }

    /// The slug of an artifact URL, and the URL itself; nil for any other link.
    public static func slug(of string: String) -> (slug: String, url: URL)? {
        guard let url = URL(string: string), let host = url.host?.lowercased(), host == "claude.ai" || host == "www.claude.ai",
              url.scheme == "https" || url.scheme == "http" else { return nil }
        let parts = url.pathComponents.filter { $0 != "/" }
        let rest: ArraySlice<String>
        if parts.first == "artifact" { rest = parts.dropFirst() }
        else if parts.count >= 2, parts[0] == "public", parts[1] == "artifacts" { rest = parts.dropFirst(2) }
        else { return nil }
        guard let slug = rest.first, !slug.isEmpty else { return nil }
        return (slug, url)
    }

    /// Lines removed or replaced can leave runs of blank lines or blank edges.
    private static func tidy(_ text: String) -> String {
        var out = text
        while out.contains("\n\n\n") { out = out.replacingOccurrences(of: "\n\n\n", with: "\n\n") }
        return out.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
