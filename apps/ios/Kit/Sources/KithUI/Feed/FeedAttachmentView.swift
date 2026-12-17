import KithKit
import SwiftUI

/// The one attachment of a post. A kind or an attachment type this app doesn't know shows nothing extra: the
/// card is the plain card.
struct FeedAttachmentView: View {
    let post: HostContract.Post
    let feed: FeedStore
    var onOpenPage: ((FeedPageRoute) -> Void)?
    @State private var showAllMerges = false

    var body: some View {
        if post.kind == "merges", !post.merges.isEmpty {
            merges
        } else {
            switch post.feedAttachment {
            case let .number(value, unit, delta): number(value, unit, delta)
            case let .page(file, shot, _): page(file: file, shot: shot)
            case let .file(file): row("doc", file.name, Self.size(file.size))
            case let .video(file): row("play.rectangle", file.name, Self.size(file.size))
            case let .link(url): linkCard(url)
            case let .blocks(blocks, twin): blocksCard(blocks, twin)
            case .unknown, nil: EmptyView()
            }
        }
    }

    // Small items fold: three PRs show, the rest sit behind one line.
    private var merges: some View {
        let all = post.merges
        let shown = showAllMerges ? all : Array(all.prefix(3))
        return VStack(alignment: .leading, spacing: 6) {
            ForEach(shown) { m in
                HStack(spacing: 8) {
                    Text(m.id).font(KithText.code.font).foregroundStyle(Palette.muted).lineLimit(1)
                    Text(m.title).font(KithText.secondary.font).foregroundStyle(Palette.ink2).lineLimit(1)
                }
            }
            if all.count > shown.count {
                Button("+\(all.count - shown.count) more") { withAnimation(Motion.layout) { showAllMerges = true } }
                    .font(KithText.secondary.font).fontWeight(.semibold).foregroundStyle(Palette.muted).buttonStyle(.plain)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// A link: the flat page card, one button that follows the link rule.
    private func linkCard(_ url: URL) -> some View {
        Button { FeedLinkOpener.open(url) } label: {
            PageCardShell {
                HStack(alignment: .center, spacing: 10) {
                    Image(systemName: FeedLinks.isClaude(url) ? "doc.text" : "link").font(.system(size: 18)).foregroundStyle(Palette.muted)
                        .frame(width: 34, height: 40)
                        .background(Palette.panel, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                    Text(FeedLinks.caption(url)).font(.system(size: 10.5, weight: .medium, design: .monospaced)).foregroundStyle(Palette.muted)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    Image(systemName: "arrow.up.right").font(.system(size: 11)).foregroundStyle(Palette.faint)
                }
                .padding(.horizontal, 10).padding(.vertical, 8)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.top, 10)
        .accessibilityLabel(FeedLinks.caption(url))
        .accessibilityHint("Opens the link")
    }

    /// A block stack in the page card's frame. Only a block's own link rows take taps (https only, the host's rule);
    /// everything else lets the tap through to the card, which opens the chat. No readable blocks: the twin as text.
    @ViewBuilder
    private func blocksCard(_ blocks: [Blocks.Block], _ twin: String) -> some View {
        if blocks.isEmpty {
            Text(twin).font(KithText.body.font).foregroundStyle(Palette.ink2).fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading).padding(.top, 6)
        } else {
            let context = BlockContext(now: Date(), onOpen: { target in
                guard target.to == .url, let href = target.href, let url = URL(string: href), url.scheme == "https" else { return }
                FeedLinkOpener.open(url)
            })
            PageCardShell {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(blocks) { BlockView(block: $0, place: .feed, context: context) }
                }
                .padding(.horizontal, 12)
            }
            .padding(.top, 10)
        }
    }

    private func number(_ value: Double, _ unit: String?, _ delta: Double?) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(Self.format(value)).font(.system(size: 28, weight: .bold, design: .rounded)).foregroundStyle(Palette.ink).monospacedDigit()
            if let unit { Text(unit).font(KithText.body.font).foregroundStyle(Palette.muted) }
            if let delta, delta != 0 {
                Label(Self.format(abs(delta)), systemImage: delta > 0 ? "arrow.up.right" : "arrow.down.right")
                    .font(KithText.secondary.font)
                    .foregroundStyle(delta > 0 ? Palette.positive : Palette.negative)
            }
        }
    }

    /// A page: the picture over a caption in one bordered frame, or a flat row when there is no picture. Tapping a
    /// page that has its file opens the reader; one without a file falls through to the card (the chat).
    @ViewBuilder
    private func page(file: SharedFile?, shot: SharedFile?) -> some View {
        let card = PageCardShell {
            if let shot, feed.shotState(shot) != .failed {
                FeedShotImage(post: post, shot: shot, feed: feed)
                Rectangle().fill(Palette.line).frame(height: 1)
                caption.padding(.top, 8).padding(.horizontal, 10).padding(.bottom, 9)
            } else {
                flat
            }
        }
        .padding(.top, 10)
        if let file, let onOpenPage {
            card.contentShape(Rectangle()).onTapGesture { onOpenPage(FeedPageRoute(post: post, file: file)) }
                .accessibilityAddTraits(.isButton)
        } else {
            card
        }
    }

    /// No picture yet (or none will come): a tile and the same caption.
    private var flat: some View {
        HStack(alignment: .center, spacing: 10) {
            PageDocTile()
            caption
        }
        .padding(.horizontal, 10).padding(.vertical, 8)
    }

    private var caption: some View {
        VStack(alignment: .leading, spacing: 2) {
            // The post's headline already sits above the card; the attachment carries no title of its own.
            Text("Page").font(.system(size: 10.5, weight: .medium, design: .monospaced)).foregroundStyle(Palette.muted)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func row(_ icon: String, _ title: String, _ detail: String?) -> some View {
        HStack(spacing: 10) {
            Image(systemName: icon).foregroundStyle(Palette.accent).frame(width: 28)
            VStack(alignment: .leading, spacing: 0) {
                Text(title).font(KithText.secondary.font).foregroundStyle(Palette.ink).lineLimit(1)
                if let detail { Text(detail).font(KithText.label.font).foregroundStyle(Palette.muted) }
            }
            Spacer(minLength: 0)
        }
        .padding(10)
        .background(Palette.background, in: RoundedRectangle(cornerRadius: KithRadius.rowTool, style: .continuous))
    }

    static func size(_ bytes: Int64) -> String { ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file) }

    static func format(_ v: Double) -> String {
        v == v.rounded() && abs(v) < 1e15 ? String(Int64(v)) : v.formatted(.number.precision(.fractionLength(0...2)))
    }
}

/// A page's picture, read through its source entry once it is on screen: 720:420, top-aligned. The frame holds its
/// place while it loads; a picture that can't be read (or isn't an image) hands the card back its plain title card.
private struct FeedShotImage: View {
    let post: HostContract.Post
    let shot: SharedFile
    let feed: FeedStore

    var body: some View {
        PageShotFrame(data: { if case let .loaded(data) = feed.shotState(shot) { data } else { nil } }())
            .task(id: "\(shot.sha256)-\(feed.shotRetry)") { await feed.loadShot(for: post, file: shot) }
    }
}
