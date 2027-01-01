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
    /// A row that opens in place (Switch account): the chevron turns down while it is open.
    case disclosure(open: Bool)
    /// Opens outside the app or its pages (Source code): `arrow.up.right`, tertiary.
    case external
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
    var warningColor: Color = Palette.warning
    /// A paused or off item: the subtitle goes tertiary.
    var dimmed = false
    /// A state dot before the subtitle (Computers: online, needs you, off).
    var dot: PageStatusDot?
    /// The title is struck through (a cancelled follow-up).
    var struck = false
    /// What the subtitle does when no variant fits: `.hide` for descriptions (whole phrase or nothing), `.truncate` otherwise.
    var whenNothingFits: SubtitleFit = .truncate
    /// The subtitle takes the lines it needs, for one that must not be cut at large text.
    var wraps = false
    /// The whole row opens the item's details.
    var open: (() -> Void)?
    @ViewBuilder let picture: Picture

    public init(title: String, subtitle: String, shorter: [String] = [], trailing: PageRowTrailing = .none, warning: Bool = false, warningColor: Color = Palette.warning, dimmed: Bool = false, dot: PageStatusDot? = nil, struck: Bool = false, whenNothingFits: SubtitleFit = .truncate, wraps: Bool = false, open: (() -> Void)? = nil, @ViewBuilder picture: () -> Picture) {
        self.title = title
        self.subtitle = subtitle
        self.shorter = shorter
        self.trailing = trailing
        self.warning = warning
        self.warningColor = warningColor
        self.dimmed = dimmed
        self.dot = dot
        self.struck = struck
        self.whenNothingFits = whenNothingFits
        self.wraps = wraps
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

    @Environment(\.dynamicTypeSize) private var typeSize
    private var large: Bool { typeSize >= .accessibility1 }

    private var content: some View {
        HStack(alignment: large ? .top : .center, spacing: 14) {
            picture.frame(width: 46, height: 46)
            VStack(alignment: .leading, spacing: 0) {
                // One line at normal sizes (titles are written to fit); from AX1 up it may wrap, never cut mid-word.
                Text(title).font(.body.weight(.medium)).strikethrough(struck).foregroundStyle(Palette.text).lineLimit(large ? 2 : 1)
                if let dot {
                    HStack(spacing: 6) {
                        Circle().fill(dot.color).frame(width: 8, height: 8).padding(.top, 2).accessibilityHidden(true)
                        SubtitleLine(text: subtitle, shorter: shorter, whenNothingFits: whenNothingFits, warning: warning, warningColor: warningColor, dimmed: dimmed)
                    }
                } else if wraps {
                    Text(subtitle).font(.subheadline).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true)
                } else {
                    SubtitleLine(text: subtitle, shorter: shorter, whenNothingFits: whenNothingFits, warning: warning, warningColor: warningColor, dimmed: dimmed)
                }
            }
            Spacer(minLength: 8)
            slot
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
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
            DoneMark(label: label)
                .font(.subheadline)
                .frame(width: 60)
        case .busy:
            ThinkingOrb(size: 18, color: Palette.secondary).frame(width: 60)
        case .text(let text):
            Text(text).font(.caption).foregroundStyle(Palette.tertiary).lineLimit(1).frame(minWidth: 60, alignment: .trailing)
        case .chevron:
            Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                .frame(width: 28, alignment: .trailing)
        case .disclosure(let open):
            Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                .rotationEffect(.degrees(open ? 90 : 0))
                .frame(width: 28, alignment: .trailing)
        case .external:
            Image(systemName: "arrow.up.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                .frame(width: 28, alignment: .trailing)
        }
    }
}
