import KithKit
import SwiftUI
import WebKit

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
    let onOpenChat: (_ chat: String, _ entry: String?) -> Void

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
                open: { onOpenChat(post.source.chat, post.source.entry) }),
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

/// "from <chat>" under the page, for a reader opened from the Feed.
struct PageFromChat {
    let name: String
    let open: () -> Void
}

/// Reads a page live: the html is downloaded from the computer and rendered in a web view that runs its script and
/// pinch-zooms like Safari. No steps, no transcript: the page, optionally a way back to its chat, and a reply box.
/// `askBar` is the open reply box; it gets a way to fold itself away and a way to close the reader.
struct PageReader<AskBar: View>: View {
    let source: PageReaderSource
    var fromChat: PageFromChat?
    var canAsk = true
    @ViewBuilder let askBar: (_ closeBar: @escaping () -> Void, _ closeReader: @escaping () -> Void) -> AskBar
    @Environment(\.dismiss) private var dismiss
    @State private var phase: Phase = .loading
    @State private var asking = false
    @State private var shareURL: URL?

    private enum Phase: Equatable {
        case loading
        case loaded(String)
        case failed
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                pageBody
                if let fromChat { fromChatRow(fromChat) }
            }
            .background(Palette.background)
            .safeAreaInset(edge: .bottom, spacing: 0) { if canAsk { dock } }
            .toolbar {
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
            .navigationBarTitleDisplayMode(.inline)
        }
        .task(id: source.id) { await load() }
    }

    private var titleBlock: some View {
        VStack(spacing: 1) {
            Text(source.title).font(KithText.topBar.font).fontWeight(.bold).foregroundStyle(Palette.ink).lineLimit(1)
            HStack(spacing: 4) {
                FeedFace(bot: source.agentBot, agent: source.agent, size: 14)
                Text(source.subtitle).font(KithText.label.font).foregroundStyle(Palette.muted).lineLimit(1)
            }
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
                Button("Retry") { Task { await load() } }.font(KithText.secondary.font).foregroundStyle(Palette.accent)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        case let .loaded(html):
            FeedPageWebView(html: html)
                .clipShape(UnevenRoundedRectangle(topLeadingRadius: 12, topTrailingRadius: 12, style: .continuous))
                .overlay(UnevenRoundedRectangle(topLeadingRadius: 12, topTrailingRadius: 12, style: .continuous).stroke(Palette.line))
                .padding(.horizontal, 10)
        }
    }

    private func fromChatRow(_ chat: PageFromChat) -> some View {
        Button(action: chat.open) {
            HStack(spacing: 6) {
                Image(systemName: "bubble.left")
                Text("from \(chat.name)").lineLimit(1)
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.caption)
            }
            .font(KithText.secondary.font)
            .foregroundStyle(Palette.accent)
            .padding(.horizontal, 16).padding(.vertical, 10)
        }
        .buttonStyle(.plain)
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
        guard let data = await source.load(),
              let html = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) else {
            phase = .failed
            return
        }
        phase = .loaded(html)
        // The share sheet wants a real file; the name keeps its extension.
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        let url = folder.appending(path: source.fileName)
        if (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)) != nil,
           (try? data.write(to: url)) != nil {
            shareURL = url
        }
    }
}

/// The page itself. Script runs; the data store is not kept; pinch zoom ignores a page's own scale limits.
private struct FeedPageWebView: UIViewRepresentable {
    let html: String

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.ignoresViewportScaleLimits = true
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        view.uiDelegate = context.coordinator
        view.scrollView.minimumZoomScale = 1
        view.scrollView.maximumZoomScale = 5
        view.scrollView.bouncesZoom = true
        view.isOpaque = false
        view.backgroundColor = .clear
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        guard context.coordinator.loaded != html else { return }
        context.coordinator.loaded = html
        view.loadHTMLString(html, baseURL: nil)
    }

    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate {
        var loaded: String?

        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
            Self.allows(action.request.url) ? .allow : .cancel
        }

        /// A link meant for a new window opens in the same view.
        func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                     for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            if action.targetFrame == nil, Self.allows(action.request.url) { webView.load(action.request) }
            return nil
        }

        static func allows(_ url: URL?) -> Bool {
            guard let scheme = url?.scheme?.lowercased() else { return false }
            return ["http", "https", "about"].contains(scheme)
        }
    }
}
