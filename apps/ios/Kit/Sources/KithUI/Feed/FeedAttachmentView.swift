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
            case let .link(url): row("link", url.host ?? url.absoluteString, nil)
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
                    .font(KithText.secondary.font).foregroundStyle(Palette.accent)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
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
        let card = VStack(spacing: 0) {
            if let shot {
                FeedShotImage(post: post, shot: shot, feed: feed)
                Rectangle().fill(Palette.line).frame(height: 0.5)
                caption.padding(.top, 8).padding(.horizontal, 10).padding(.bottom, 9)
            } else {
                flat
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.background)
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Palette.line))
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
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "doc.text").font(.system(size: 18)).foregroundStyle(Palette.muted)
                .frame(width: 34, height: 40)
                .background(Palette.panel, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            caption
        }
        .padding(.horizontal, 10).padding(.vertical, 8)
    }

    private var caption: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(post.title).font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.ink).lineLimit(1)
            if !post.line.isEmpty {
                Text(post.line).font(.system(size: 12)).foregroundStyle(Palette.muted).lineLimit(2)
            }
            Text("Page").font(.system(size: 10.5, design: .monospaced)).foregroundStyle(Palette.faint)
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

/// A page's picture, read through its source entry once it is on screen: 720:420, top-aligned. Until it comes
/// (or if it never does) the frame holds its place.
private struct FeedShotImage: View {
    let post: HostContract.Post
    let shot: SharedFile
    let feed: FeedStore
    @State private var image: UIImage?

    var body: some View {
        Palette.panel
            .aspectRatio(720.0 / 420.0, contentMode: .fit)
            .overlay(alignment: .top) {
                if let image { Image(uiImage: image).resizable().scaledToFill() }
            }
            .clipped()
            .task(id: shot.id) {
                if let data = await feed.shot(for: post, file: shot) { image = UIImage(data: data) }
            }
    }
}
