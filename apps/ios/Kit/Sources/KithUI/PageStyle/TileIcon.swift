import KithKit
import SwiftUI

/// The panel tile behind a row's or page header's SF Symbol.
public struct TileIcon: View {
    let systemName: String

    public init(systemName: String) { self.systemName = systemName }

    public var body: some View {
        RoundedRectangle(cornerRadius: 12, style: .continuous)
            .fill(Palette.bubbleAgent)
            .overlay(Image(systemName: systemName).font(.system(size: 18, weight: .medium)).foregroundStyle(Palette.text))
    }
}
