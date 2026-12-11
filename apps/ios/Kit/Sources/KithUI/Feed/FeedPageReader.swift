import KithKit
import SwiftUI

/// The page a Feed post points at: the post and its html file. One value per post, so a double tap presents once.
struct FeedPageRoute: Identifiable, Equatable {
    let post: HostContract.Post
    let file: SharedFile
    var id: String { post.id }
}

/// The Feed's reader: a post's page, with a way back to the post's chat and the post's reply box.
struct FeedPageReader: View {
    let route: FeedPageRoute
    let feed: FeedStore
    let onOpenChat: FeedOpenChat

    private var post: HostContract.Post { route.post }
    private var agentBot: Bot? { feed.agentBot(post.agent) }
    private var agentName: String { agentBot?.name ?? post.agent }
    private var removed: Bool { feed.isChatRemoved(post) }

    var body: some View {
        PageReader(
            source: PageReaderSource(
                id: route.id, title: post.title, fileName: route.file.name, agentBot: agentBot, agent: post.agent,
                subtitle: "\(agentName) · page · \(RelativeTime.short(Date(timeIntervalSince1970: Double(post.updatedAt) / 1000)))",
                load: { await feed.pageBytes(for: post, file: route.file) }),
            fromChat: removed ? nil : PageFromChat(
                name: feed.chat(post.source.chat)?.name ?? agentName,
                open: { onOpenChat(post.source.chat, post.source.entry, post.source.thread, FeedOpen.factDate(post)) }),
            back: "Feed",
            canAsk: !removed
        ) { closeBar, _ in
            FeedReplyBar(post: post, feed: feed, onClose: closeBar)
        }
    }
}

/// What a reader shows and reads: a title, who made the page, its file name (for Share) and how its bytes arrive.
struct PageReaderSource: Identifiable {
    let id: String
    let title: String
    let fileName: String
    let agentBot: Bot?
    let agent: String
    /// The line under the title, after the agent's face.
    let subtitle: String
    let load: @MainActor () async -> Data?
}

/// The way back to the message a page came from, for a reader opened from the Feed: the agent line under the title.
struct PageFromChat {
    let name: String
    let open: () -> Void
}

/// Reads a page live: the html or markdown is downloaded from the computer and shown by the page host (PageWebView),
/// a web view that runs its script, draws its diagrams and pinch-zooms like Safari. No steps, no transcript: the
/// page, optionally a way back to its message (the agent line), and a reply box.
/// `askBar` is the open reply box; it gets a way to fold itself away and a way to close the reader.
struct PageReader<AskBar: View>: View {
    let source: PageReaderSource
    var fromChat: PageFromChat?
    /// The previous page's name: with it the reader wears the v5 inner-page bar (Back, one ••• menu, no title);
    /// without it the older bar with the title block.
    var back: String?
    var canAsk = true
    @ViewBuilder let askBar: (_ closeBar: @escaping () -> Void, _ closeReader: @escaping () -> Void) -> AskBar
    @Environment(\.dismiss) private var dismiss
    @State private var phase: Phase = .loading
    @State private var asking = false
    @State private var shareURL: URL?
    @State private var diagram: PageDiagram?
    @State private var link: PageLink?

    private enum Phase: Equatable {
        case loading
        case loaded(PageHostPage)
        case failed
    }

    var body: some View {
        NavigationStack {
            pageBody.background(Palette.background)
            .safeAreaInset(edge: .bottom, spacing: 0) { if canAsk { dock } }
            .safeAreaInset(edge: .top, spacing: 0) { if let back { v5Bar(back) } }
            .toolbar(back == nil ? .visible : .hidden, for: .navigationBar)
            .toolbar {
                if back == nil {
                ToolbarItem(placement: .topBarLeading) {
                    Button { dismiss() } label: { Image(systemName: "chevron.left") }.accessibilityLabel("Back")
                }
                ToolbarItem(placement: .principal) { titleBlock }
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        if let shareURL { ShareLink(item: shareURL) { Label("Share", systemImage: "square.and.arrow.up") } }
                    } label: { Image(systemName: "ellipsis") }
                        .disabled(shareURL == nil)
                        .accessibilityLabel("More")
                }
                }
            }
            .navigationBarTitleDisplayMode(.inline)
        }
        .fullScreenCover(item: $diagram) { PageDiagramViewer(diagram: $0) }
        .sheet(item: $link) { SafariView(url: $0.url).ignoresSafeArea() }
        .task(id: source.id) { await load() }
    }

    /// The v5 bar: Back named for the previous page and one ••• menu holding Share and the way to the message.
    private func v5Bar(_ back: String) -> some View {
        ScreenHeader {
            BackButton(label: back) { dismiss() }
        } title: {
            EmptyView()
        } trailing: {
            Menu {
                if let shareURL { ShareLink(item: shareURL) { Label("Share", systemImage: "square.and.arrow.up") } }
                if let fromChat { Button("Open the message", systemImage: "bubble.left", action: fromChat.open) }
            } label: { BarButtonLabel(systemImage: "ellipsis") }
                .disabled(shareURL == nil && fromChat == nil)
                .accessibilityLabel("More")
        }
    }

    private var titleBlock: some View {
        VStack(spacing: 1) {
            Text(source.title).font(KithText.topBar.font).fontWeight(.bold).foregroundStyle(Palette.ink).lineLimit(1)
            agentLine
        }
    }

    /// "architect · page · 2h". With a source message it is the tap that opens it, marked by a small chevron.
    @ViewBuilder
    private var agentLine: some View {
        let line = HStack(spacing: 4) {
            FeedFace(bot: source.agentBot, agent: source.agent, size: 14)
            Text(source.subtitle).font(KithText.label.font).foregroundStyle(Palette.muted).lineLimit(1)
            if fromChat != nil { Image(systemName: "chevron.right").font(.system(size: 9, weight: .semibold)).foregroundStyle(Palette.muted) }
        }
        if let fromChat {
            Button(action: fromChat.open) { line.contentShape(Rectangle()) }
                .buttonStyle(.plain)
                .accessibilityLabel("\(source.subtitle), open the message")
        } else {
            line
        }
    }

    @ViewBuilder
    private var pageBody: some View {
        switch phase {
        case .loading:
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        case .failed:
            VStack(spacing: 10) {
                Text("This page didn't load.").font(KithText.secondary.font).foregroundStyle(Palette.muted)
                Button("Try again") { Task { await load() } }.font(KithText.secondary.font).foregroundStyle(Palette.ink)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        case let .loaded(page):
            PageWebView(page: page, onOpenLink: { link = PageLink(url: $0) }, onOpenDiagram: { diagram = $0 })
                .id(page.id)
                .clipShape(UnevenRoundedRectangle(topLeadingRadius: 12, topTrailingRadius: 12, style: .continuous))
                .overlay(UnevenRoundedRectangle(topLeadingRadius: 12, topTrailingRadius: 12, style: .continuous).stroke(Palette.line))
                .padding(.horizontal, 10)
        }
    }

    /// The reply box opens on a tap so the keyboard doesn't cover the page on arrival.
    @ViewBuilder
    private var dock: some View {
        Group {
            if asking {
                askBar({ withAnimation(Motion.layout) { asking = false } }, { dismiss() })
            } else {
                Button { withAnimation(Motion.layout) { asking = true } } label: {
                    Text("Ask about this page…")
                        .font(KithText.body.font).foregroundStyle(Palette.muted)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 12).padding(.vertical, 10)
                        .background(Palette.background, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(.bar)
    }

    @MainActor private func load() async {
        phase = .loading
        guard let data = await source.load(), let text = PageHostPrelude.text(from: data) else {
            phase = .failed
            return
        }
        // The host serves UTF-8 whatever the file was, so a Latin-1 page is converted once here.
        phase = .loaded(PageHostPage(fileName: source.fileName, bytes: Data(text.utf8)))
        // The share sheet wants a real file; the name keeps its extension.
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        let url = folder.appending(path: source.fileName)
        if (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)) != nil,
           (try? data.write(to: url)) != nil {
            shareURL = url
        }
    }
}

#if DEBUG
/// The `-kithDemoScreens feed-page-reader` shot: the Feed's reader (v5 bar, Back "Feed", ••• menu) on a small page.
public struct FeedPageReaderDemo: View {
    public init() {}

    public var body: some View {
        PageReader(
            source: PageReaderSource(
                id: "feed-page-demo", title: "Photo Sync: Plan Review", fileName: "plan.html", agentBot: nil, agent: "architect",
                subtitle: "architect · page · 2h",
                load: { Data("<html><body style='font-family:-apple-system;padding:20px'><h2>Photo Sync: Plan Review</h2><p>Three steps, one open question.</p></body></html>".utf8) }),
            fromChat: PageFromChat(name: "architect", open: {}),
            back: "Feed"
        ) { _, _ in EmptyView() }
            .background(Palette.background)
    }
}
#endif
