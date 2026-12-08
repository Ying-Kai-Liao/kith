import KithKit
import SwiftUI
import UIKit

/// The caption and frame both chat page cards share: a title over a mono kind line, an optional picture above, and an
/// optional trailing arrow. Under the agent's text, no bubble, the column's width up to 320 pt.
struct ChatPageCardBody: View {
    let title: String
    let kind: String
    /// A picture of the page (720:420, top-aligned) over the caption; nil is the flat row with the doc tile.
    var picture: Data?
    var arrow = false

    static let maxWidth: CGFloat = 320

    var body: some View {
        PageCardShell {
            if let picture {
                PageShotFrame(data: picture)
                Rectangle().fill(Palette.line).frame(height: 1)
                caption.padding(.top, 8).padding(.horizontal, 10).padding(.bottom, 9)
            } else {
                HStack(alignment: .center, spacing: 10) {
                    PageDocTile()
                    caption
                    if arrow {
                        Image(systemName: "arrow.up.right").font(.system(size: BlockMetrics.linkArrow, weight: .semibold))
                            .foregroundStyle(Palette.faint)
                    }
                }
                .padding(.horizontal, 10).padding(.vertical, 8)
            }
        }
        .frame(maxWidth: Self.maxWidth, alignment: .leading)
        .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private var caption: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(KithText.secondary.font).fontWeight(.semibold).foregroundStyle(Palette.ink).lineLimit(2)
                .multilineTextAlignment(.leading)
            Text(kind).font(.system(size: 10.5, weight: .medium, design: .monospaced)).foregroundStyle(Palette.muted)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// An .html or .md file an agent shared in the chat: a page card that opens the live reader. The host shoots pictures only for
/// Feed page posts, so a chat file has none and shows the flat row.
struct ChatPageCard: View {
    let entry: Entry
    let file: SharedFile
    @Environment(BotStore.self) private var model
    @State private var reading = false

    private var title: String { ArtifactLinks.pageTitle(fileName: file.name) }

    var body: some View {
        ChatPageCardBody(title: title, kind: "Page")
            .onTapGesture { reading = true }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Page, \(title)")
            .accessibilityAddTraits(.isButton)
            .fullScreenCover(isPresented: $reading) { reader }
    }

    private var reader: some View {
        let agentId = entry.data.author ?? entry.botId
        let agent = model.bots[agentId]
        let name = agent?.name ?? agentId
        let chatId = entry.botId
        let thread = entry.threadId
        return PageReader(
            source: PageReaderSource(
                id: file.id, title: title, fileName: file.name, agentBot: agent, agent: agentId,
                subtitle: "\(name) · page · \(RelativeTime.short(Date(timeIntervalSince1970: Double(entry.createdAt) / 1000)))",
                load: { [model, entry, file] in await model.fileDownloads.bytes(client: model.client, entry: entry, file: file) }),
            canAsk: model.bots[chatId] != nil
        ) { closeBar, closeReader in
            // The question goes into this chat as typed; the reader closes and the chat shows the new message.
            PageAskBar(onClose: closeBar) { text in
                model.send(text, to: chatId, thread: thread)
                closeReader()
            }
        }
    }
}

/// The reply box of a reader opened from a chat: one field, sent into the chat it came from.
struct PageAskBar: View {
    let onClose: () -> Void
    let send: (String) -> Void
    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField("Ask about this page…", text: $text, axis: .vertical)
                .lineLimit(1...4)
                .font(KithText.body.font)
                .focused($focused)
                .padding(.horizontal, 12).padding(.vertical, 8)
                .background(Palette.background, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            Button { send(text) } label: {
                Image(systemName: "arrow.up.circle.fill").font(.system(size: 30))
                    .symbolRenderingMode(.palette)
                    .foregroundStyle(Palette.background, canSend ? Palette.ink : Palette.faint)
            }
            .disabled(!canSend)
            .accessibilityLabel("Send")
        }
        .onAppear { focused = true }
    }

    private var canSend: Bool { !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
}

/// A Claude artifact an agent linked: a flat card that opens the link outside Kith (the Claude app if installed, else
/// Safari). claude.ai needs a sign-in the app doesn't have, so it never opens in a web view here.
struct ArtifactCard: View {
    let link: ArtifactLink
    @Environment(\.openURL) private var openURL

    var body: some View {
        ChatPageCardBody(title: link.title, kind: "Claude artifact", arrow: true)
            .onTapGesture { openURL(link.url) }
            .contextMenu {
                Button { UIPasteboard.general.url = link.url } label: { Label("Copy link", systemImage: "link") }
                ShareLink(item: link.url) { Label("Share", systemImage: "square.and.arrow.up") }
                Button { openInSafari() } label: { Label("Open in Safari", systemImage: "safari") }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Claude artifact, \(link.title), opens outside Kith")
            .accessibilityAddTraits(.isButton)
    }
}

extension ArtifactCard {
    /// The universal link would go to the Claude app when it is installed; x-safari-https always opens Safari. A
    /// phone that can't open it falls back to the plain link.
    func openInSafari() {
        guard var parts = URLComponents(url: link.url, resolvingAgainstBaseURL: false) else { return openURL(link.url) }
        parts.scheme = "x-safari-\(parts.scheme ?? "https")"
        guard let safari = parts.url else { return openURL(link.url) }
        UIApplication.shared.open(safari) { opened in
            if !opened { Task { @MainActor in openURL(link.url) } }
        }
    }
}

/// The cards under an agent's text: one per page, 6 pt apart.
struct ArtifactCards: View {
    let links: [ArtifactLink]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(links) { ArtifactCard(link: $0) }
        }
    }
}
