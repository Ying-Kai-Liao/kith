import KithKit
import SwiftUI

/// One picture or a video poster, from a host file id (never a URL). Missing: a panel tile, the photo symbol and the alt.
struct ImageBlockView: View {
    let image: Blocks.ImageBlock
    let context: BlockContext

    private var ratio: CGFloat {
        switch image.ratio ?? .wide {
        case .wide: 16.0 / 9.0
        case .square: 1
        case .tall: 4.0 / 5.0
        }
    }

    private var isVideo: Bool { image.video == true }

    var body: some View {
        VStack(alignment: .leading, spacing: BlockMetrics.captionGap) {
            if isVideo {
                Button { context.onOpen(Blocks.Target(to: .file, ref: image.file)) } label: { picture }
                    .buttonStyle(PressScale())
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text(image.alt))
                    .accessibilityHint(Text("Plays the video"))
                    .accessibilityAddTraits(.isButton)
            } else {
                picture
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text(image.alt))
                    .accessibilityAddTraits(.isImage)
            }
            if let caption = image.caption, !caption.isEmpty {
                Text(caption).font(.footnote).foregroundStyle(Palette.muted)
            }
        }
    }

    private var picture: some View {
        Color.clear
            .aspectRatio(ratio, contentMode: .fit)
            .overlay {
                if let loaded = context.loadImage(image.file) {
                    loaded.resizable().scaledToFill()
                } else {
                    VStack(spacing: 6) {
                        Image(systemName: "photo").font(.title2).foregroundStyle(Palette.faint)
                        Text(image.alt).font(.caption).foregroundStyle(Palette.muted).multilineTextAlignment(.center).lineLimit(3)
                    }
                    .padding(12)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Palette.panel)
                }
            }
            .overlay {
                if isVideo {
                    Image(systemName: "play.fill").font(.body).foregroundStyle(.white)
                        .frame(width: BlockMetrics.playDisc, height: BlockMetrics.playDisc)
                        .background(Palette.ink.opacity(0.45), in: Circle())
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if isVideo, let seconds = image.seconds {
                    Text(BlockFormat.duration(seconds)).font(.caption2.weight(.semibold)).monospacedDigit().foregroundStyle(.white)
                        .padding(.horizontal, 6).padding(.vertical, 2)
                        .background(Palette.ink.opacity(0.5), in: RoundedRectangle(cornerRadius: BlockMetrics.durationRadius, style: .continuous))
                        .padding(BlockMetrics.durationInset)
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: BlockMetrics.imageRadius, style: .continuous))
    }
}

/// How far an outcome has got: the label, "14 of 16 merged" in mono, and a 4 pt bar.
struct ProgressBlockView: View {
    let progress: Blocks.ProgressBlock

    private var fraction: Double {
        progress.total > 0 ? min(1, max(0, Double(progress.done) / Double(progress.total))) : 0
    }

    var body: some View {
        VStack(alignment: .leading, spacing: BlockMetrics.progressGap) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .firstTextBaseline) { label; Spacer(minLength: 8); count }
                VStack(alignment: .leading, spacing: 2) { label; count }
            }
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(Palette.line)
                    Capsule().fill(Palette.ink).frame(width: geo.size.width * fraction)
                }
            }
            .frame(height: BlockMetrics.progressBar)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(progress.label))
        .accessibilityValue(Text(BlockFormat.progress(progress)))
    }

    private var label: some View {
        Text(progress.label).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink)
    }

    private var count: some View {
        Text(BlockFormat.progress(progress)).kithText(.code).foregroundStyle(Palette.tertiary)
    }
}

/// Somewhere else in Kith or on the web. A topic, project, agent or person is a chip; a page, file or url a row.
/// A target this version doesn't know, or a url that isn't https, is its label as plain text that can't be tapped.
struct LinkBlockView: View {
    let link: Blocks.LinkBlock
    let context: BlockContext

    private var title: String { link.label ?? link.ref ?? link.href ?? "" }

    private var target: Blocks.Target? {
        switch link.to {
        case .unknown: nil
        case .url: link.href.flatMap { URL(string: $0)?.scheme == "https" ? Blocks.Target(to: .url, href: $0) : nil }
        default: Blocks.Target(to: link.to, ref: link.ref)
        }
    }

    var body: some View {
        if let target {
            Button { context.onOpen(target) } label: { shape }
                .buttonStyle(PressScale())
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(spoken))
                .accessibilityAddTraits(.isLink)
        } else {
            Text(title).font(.footnote).foregroundStyle(Palette.muted).frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var spoken: String {
        switch link.to {
        case .topic: "Topic, \(title)"
        case .project: "Project, \(title)"
        case .agent: "Agent, \(title)"
        case .person: "Person, \(title)"
        case .url: "\(title), link to \(domain ?? "the web")"
        default: title
        }
    }

    private var domain: String? { link.href.flatMap { URL(string: $0)?.host() } }

    @ViewBuilder private var shape: some View {
        switch link.to {
        case .page, .file, .url: rowShape
        default: chip
        }
    }

    private var symbol: String {
        switch link.to {
        case .topic: "text.bubble"
        case .project: "folder"
        case .agent: "person.crop.circle"
        case .person: "person"
        default: "link"
        }
    }

    private var chip: some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).font(.system(size: BlockMetrics.chipSymbol)).foregroundStyle(Palette.muted)
            chipText
        }
        .padding(.vertical, BlockMetrics.chipPaddingV).padding(.horizontal, BlockMetrics.chipPaddingH)
        .background(Palette.panel, in: RoundedRectangle(cornerRadius: BlockMetrics.chipRadius, style: .continuous))
        .frame(maxWidth: .infinity, minHeight: BlockMetrics.tapTarget, alignment: .leading)
        .contentShape(Rectangle())
    }

    /// "from **Name**": the lead-in muted, the name semibold ink.
    private var chipText: some View {
        let label = title
        let parts = label.hasPrefix("from ") ? (String(label.prefix(5)), String(label.dropFirst(5))) : ("", label)
        return (Text(parts.0).foregroundStyle(Palette.muted) + Text(parts.1).fontWeight(.semibold).foregroundStyle(Palette.ink))
            .font(.caption.weight(.medium))
    }

    private var rowShape: some View {
        HStack(spacing: 10) {
            thumb
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink).lineLimit(2)
                if let domain { Text(domain).font(.footnote).foregroundStyle(Palette.ink2).lineLimit(1) }
            }
            Spacer(minLength: 4)
            Image(systemName: "arrow.up.right").font(.system(size: BlockMetrics.linkArrow, weight: .semibold)).foregroundStyle(Palette.faint)
        }
        .padding(.vertical, BlockMetrics.linkRowPaddingV).padding(.horizontal, BlockMetrics.linkRowPaddingH)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(RoundedRectangle(cornerRadius: BlockMetrics.factsRadius, style: .continuous).strokeBorder(Palette.line, lineWidth: BlockMetrics.ringWidth))
        .contentShape(RoundedRectangle(cornerRadius: BlockMetrics.factsRadius, style: .continuous))
    }

    @ViewBuilder private var thumb: some View {
        let shape = RoundedRectangle(cornerRadius: BlockMetrics.leadTileRadius, style: .continuous)
        if let file = link.thumb, let image = context.loadImage(file) {
            image.resizable().scaledToFill().frame(width: BlockMetrics.linkThumb, height: BlockMetrics.linkThumb).clipShape(shape)
        } else {
            shape.fill(Palette.panel).frame(width: BlockMetrics.linkThumb, height: BlockMetrics.linkThumb)
                .overlay(Image(systemName: "doc.text").font(.system(size: BlockMetrics.leadSymbol, weight: .medium)).foregroundStyle(Palette.muted))
        }
    }
}
