import KithKit
import SwiftUI

/// The bordered frame of a page card, shared by the Feed and the chat: 12 pt radius, hairline, the page background.
struct PageCardShell<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 0) { content }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.background)
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Palette.line))
    }
}

/// The 34x40 `doc.text` tile of a card with no picture.
struct PageDocTile: View {
    var body: some View {
        Image(systemName: "doc.text").font(.system(size: 18)).foregroundStyle(Palette.muted)
            .frame(width: 34, height: 40)
            .background(Palette.panel, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
    }
}

/// A page's picture at 720:420, top-aligned. The frame holds its place while the picture (nil) is not there yet.
struct PageShotFrame: View {
    let data: Data?

    var body: some View {
        Palette.panel
            .aspectRatio(720.0 / 420.0, contentMode: .fit)
            .overlay(alignment: .top) {
                if let data, let image = UIImage(data: data) {
                    Image(uiImage: image).resizable().scaledToFill()
                }
            }
            .clipped()
    }
}
