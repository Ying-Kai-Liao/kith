import KithKit
import SwiftUI

/// An agent as a glance card: its icon, name and state.
struct AgentCard: View {
    let backend: Backend
    /// Set in a carousel; nil shares the row's width.
    var width: CGFloat?
    let action: () -> Void

    private var status: String {
        if backend.installed != true, backend.curated == true { return "Not installed" }
        if backend.needsNode { return "Needs Node.js" }
        if backend.installed != true { return "Sets up on first use" }
        return backend.signedIn == false ? "Not signed in" : "Added"
    }

    var body: some View {
        GlanceCard(title: backend.name, status: status, width: width, action: action) {
            AgentIcon(registry: backend.registry ?? backend.id, size: 34)
                .frame(width: 64, height: 64)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        }
        .help(backend.name)
    }
}

/// A service's logo from its website favicon, on a white tile; its initial otherwise.
struct ServiceLogo: View {
    let website: String?
    /// The service's own domain when it's known (a login's site), even github.com.
    var site: String?
    let name: String
    /// MCP Registry names are reverse-DNS ("com.notion/mcp"): the owner's domain.
    var registryName: String?
    var size: CGFloat = 46

    var domain: String? {
        if let site { return site }
        if let website, let host = URL(string: website)?.host(), host != "github.com" { return host }
        guard let owner = registryName?.split(separator: "/").first else { return nil }
        let labels = owner.split(separator: ".")
        // io.github.<user> is a GitHub account, not the service's own site.
        guard labels.count >= 2, !(labels[0] == "io" && labels[1] == "github") else {
            return name.localizedCaseInsensitiveContains("github") ? "github.com" : nil
        }
        return "\(labels[1]).\(labels[0])"
    }

    private var faviconURL: URL? {
        domain.flatMap { URL(string: "https://www.google.com/s2/favicons?domain=\($0)&sz=128") }
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
        ZStack {
            shape.fill(Palette.bubbleAgent)
            Text(name.first.map { String($0).uppercased() } ?? "?")
                .font(.system(size: size * 0.4, weight: .semibold, design: .rounded))
                .foregroundStyle(Palette.text)
            if let faviconURL {
                AsyncImage(url: faviconURL) { phase in
                    if let image = phase.image {
                        ZStack {
                            shape.fill(.white)
                            image.resizable().interpolation(.high).scaledToFit().padding(size * 0.2)
                        }
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(shape)
    }
}

struct TileIcon: View {
    let systemName: String

    var body: some View {
        RoundedRectangle(cornerRadius: 12, style: .continuous)
            .fill(Palette.bubbleAgent)
            .overlay(Image(systemName: systemName).font(.system(size: 18, weight: .medium)).foregroundStyle(Palette.text))
    }
}

struct SkillGlyph: View {
    var body: some View {
        RoundedRectangle(cornerRadius: 12, style: .continuous)
            .fill(Palette.bubbleAgent)
            .overlay(Image(systemName: "book.pages").foregroundStyle(Palette.text))
    }
}

/// Text that opens a web page (replaces the system `Link`).
struct WebLink: View {
    let title: String
    let url: URL
    @Environment(\.openURL) private var openURL

    init(_ title: String, url: URL) {
        self.title = title
        self.url = url
    }

    var body: some View {
        Button(title) { openURL(url) }
            .buttonStyle(.plain)
            .foregroundStyle(Palette.text)
            .underline()
            .help(url.absoluteString)
    }
}

/// A description cut by `SubtitleRule`: the first candidate that fits one line at the width the row gives it, else no
/// line at all. One helper for every row that shows a description (Apps, catalogue, Installed, skills). The 2 pt gap to
/// the title lives here, so a row with no subtitle has a title alone, centred in its 46 pt.
struct FittedSubtitle: View {
    let description: String?
    var font: Font = .subheadline

    var body: some View {
        let lines = SubtitleRule.candidates(description)
        if !lines.isEmpty {
            ViewThatFits(in: .horizontal) {
                ForEach(lines, id: \.self) { line in
                    Text(line).font(font).foregroundStyle(Palette.secondary).fixedSize(horizontal: true, vertical: false).padding(.top, 2)
                }
                Color.clear.frame(width: 0, height: 0)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
