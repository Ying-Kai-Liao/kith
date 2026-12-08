import KithKit
import SwiftUI

/// The panel tile behind a row's or page header's SF Symbol. It fills the frame the caller gives it; pass `size`
/// to draw it at a fixed size with the radius (0.26 × size) and glyph scaled with it: 64 for a page about one thing.
public struct TileIcon: View {
    let systemName: String
    var size: CGFloat?

    public init(systemName: String, size: CGFloat? = nil) {
        self.systemName = systemName
        self.size = size
    }

    public var body: some View {
        RoundedRectangle(cornerRadius: size.map { $0 * 0.26 } ?? 12, style: .continuous)
            .fill(Palette.bubbleAgent)
            .overlay(Image(systemName: systemName).font(.system(size: size.map { $0 * 28 / 64 } ?? 18, weight: .medium)).foregroundStyle(Palette.text))
            .frame(width: size, height: size)
    }
}
