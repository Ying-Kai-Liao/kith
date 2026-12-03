import KithKit
import SwiftUI

/// Pressed or hovered fill for a row: panel at 60%, corner 16. Chat adopts this plus `PressScale` only.
public struct PageRowPressStyle: ButtonStyle {
    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        PressFill(configuration: configuration)
    }

    private struct PressFill: View {
        let configuration: ButtonStyleConfiguration
        @State private var hovering = false

        var body: some View {
            configuration.label
                .background(
                    (hovering || configuration.isPressed ? Palette.bubbleAgent.opacity(0.6) : .clear),
                    in: RoundedRectangle(cornerRadius: 16, style: .continuous)
                )
                .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                .animation(Motion.hover, value: configuration.isPressed)
                .onHover { h in withAnimation(Motion.hover) { hovering = h } }
        }
    }
}

/// What sits in a row's 60 pt trailing slot.
public enum PageRowTrailing {
    case none
    /// An action pill ("Add", "New"). With no `open` on the row, the whole row does this too.
    case pill(String, action: () -> Void)
    /// Done: a checkmark, icon only, spoken as `label`.
    case done(label: String)
    case busy
    /// A short status word or time, `.caption` tertiary.
    case text(String)
    case chevron
}

/// A browsable row: picture 46, title and subtitle, one trailing slot. The picture is a `ServiceLogo`, a `TileIcon`
/// or a bot face with no tile behind it.
public struct PageRow<Picture: View>: View {
    let title: String
    let subtitle: String
    /// Shorter versions of the subtitle, longest first: the row shows the first one that fits its width, so it is never cut with "…".
    var shorter: [String] = []
    var trailing: PageRowTrailing = .none
    /// The subtitle names a problem ("Signed out"): warning colour.
    var warning = false
    /// The whole row opens the item's details.
    var open: (() -> Void)?
    @ViewBuilder let picture: Picture

    public init(title: String, subtitle: String, shorter: [String] = [], trailing: PageRowTrailing = .none, warning: Bool = false, open: (() -> Void)? = nil, @ViewBuilder picture: () -> Picture) {
        self.title = title
        self.subtitle = subtitle
        self.shorter = shorter
        self.trailing = trailing
        self.warning = warning
        self.open = open
        self.picture = picture()
    }

    private var rowAction: (() -> Void)? {
        if let open { return open }
        if case .pill(_, let action) = trailing { return action }
        return nil
    }

    public var body: some View {
        if let rowAction {
            Button(action: rowAction) { content }.buttonStyle(PageRowPressStyle())
        } else {
            content
        }
    }

    private var content: some View {
        HStack(spacing: 14) {
            picture.frame(width: 46, height: 46)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                subtitleView
            }
            Spacer(minLength: 8)
            slot
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder private var subtitleView: some View {
        if shorter.isEmpty {
            subtitleText(subtitle)
        } else {
            ViewThatFits(in: .horizontal) {
                ForEach(Array(([subtitle] + shorter).enumerated()), id: \.offset) { _, text in subtitleText(text).fixedSize(horizontal: true, vertical: false) }
                // Nothing fit: the shortest one, truncated, as a last resort.
                subtitleText(shorter.last ?? subtitle)
            }
        }
    }

    private func subtitleText(_ text: String) -> some View {
        Text(text).font(.subheadline.monospacedDigit()).foregroundStyle(warning ? Palette.warning : Palette.secondary).lineLimit(1)
    }

    @ViewBuilder private var slot: some View {
        switch trailing {
        case .none:
            Color.clear.frame(width: 60, height: 1)
        case .pill(let label, _):
            // Only a look: the row's own button fires the action, so the pill never fights it for the tap.
            Text(label)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Palette.text)
                .padding(.horizontal, 16)
                .padding(.vertical, 7)
                .background(Palette.bubbleAgent, in: Capsule())
                .frame(minWidth: 60)
        case .done(let label):
            Label(label, systemImage: "checkmark")
                .labelStyle(.iconOnly)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Palette.secondary)
                .frame(width: 60)
                .accessibilityLabel(label)
        case .busy:
            ThinkingOrb(size: 18, color: Palette.secondary).frame(width: 60)
        case .text(let text):
            Text(text).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(1).frame(minWidth: 60, alignment: .trailing)
        case .chevron:
            Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                .frame(width: 60, alignment: .trailing)
        }
    }
}
