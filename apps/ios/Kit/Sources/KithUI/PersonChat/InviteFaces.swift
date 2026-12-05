import KithKit
import SwiftUI

/// The small pill the invite and welcome screens put after an agent's name ("Can work", "Can ask", "Group"): the filled
/// variant for a level, the outlined one for a group.
public struct InviteChip: View {
    let text: String
    var outlined = false

    public init(_ text: String, outlined: Bool = false) {
        self.text = text
        self.outlined = outlined
    }

    public var body: some View {
        Text(text).font(.system(size: 11, weight: .semibold)).foregroundStyle(Palette.ink2)
            .padding(.horizontal, 7).padding(.vertical, 2)
            .background(outlined ? Color.clear : Palette.panel, in: Capsule())
            .overlay(Capsule().strokeBorder(Palette.border, lineWidth: outlined ? 1 : 0))
    }
}
