import KithKit
import SwiftUI

/// The big identity header of a hub page: picture, name, context line, optional action pills.
/// It scrolls with the page; it is not a navigation title. The caller sizes `picture` (agent face 56, no tile; a
/// page about one thing uses 64 and `pictureGap` 14).
public struct IdentityHeader<Picture: View, Context: View, Actions: View>: View {
    let name: String
    @ViewBuilder let picture: Picture
    @ViewBuilder let context: Context
    @ViewBuilder let actions: Actions
    let top: CGFloat
    let pictureGap: CGFloat

    public init(name: String, top: CGFloat = 28, pictureGap: CGFloat = 10, @ViewBuilder picture: () -> Picture, @ViewBuilder context: () -> Context, @ViewBuilder actions: () -> Actions) {
        self.name = name
        self.top = top
        self.pictureGap = pictureGap
        self.picture = picture()
        self.context = context()
        self.actions = actions()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: pictureGap) {
                picture
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).font(.title2.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                    context
                }
            }
            actions
        }
        .padding(.top, top)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension IdentityHeader where Actions == EmptyView {
    public init(name: String, top: CGFloat = 28, pictureGap: CGFloat = 10, @ViewBuilder picture: () -> Picture, @ViewBuilder context: () -> Context) {
        self.init(name: name, top: top, pictureGap: pictureGap, picture: picture, context: context, actions: { EmptyView() })
    }
}

/// The header's context line.
public struct PageContextLine: View {
    let text: String
    public init(_ text: String) { self.text = text }

    public var body: some View {
        Text(text).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
    }
}

/// The context line as a menu: the text and a small chevron.
public struct PageContextMenu<MenuContent: View>: View {
    let text: String
    @ViewBuilder let menu: MenuContent

    public init(text: String, @ViewBuilder menu: () -> MenuContent) {
        self.text = text
        self.menu = menu()
    }

    public var body: some View {
        Menu {
            menu
        } label: {
            HStack(spacing: 4) {
                Text(text).lineLimit(1)
                Image(systemName: "chevron.down").font(.caption2.weight(.semibold))
            }
            .font(.subheadline)
            .foregroundStyle(Palette.secondary)
        }
    }
}

/// An action pill: ink text on a panel capsule, with an optional SF Symbol.
public struct PagePill: View {
    let title: String
    var systemImage: String?
    let action: () -> Void

    public init(title: String, systemImage: String? = nil, action: @escaping () -> Void) {
        self.title = title
        self.systemImage = systemImage
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if let systemImage { Image(systemName: systemImage) }
                Text(title)
            }
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 16)
            .padding(.vertical, 7)
            .background(Palette.bubbleAgent, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
    }
}

/// The summary line under the header: up to three faces or logos (26 pt each, passed in) overlapping by 8, 10 pt from
/// two lines of text. With an `action` the whole row is a button with a chevron; without one it is plain text.
/// `warning` is appended to the first line in the attention colour ("3 routines · 1 failed").
public struct SummaryRow<Faces: View>: View {
    let primary: String
    var warning: String?
    var secondary: String?
    var action: (() -> Void)?
    /// False with no faces, so the text sits on the page's text edge instead of 10 pt in.
    var hasFaces = true
    @ViewBuilder let faces: Faces

    public init(primary: String, warning: String? = nil, secondary: String? = nil, action: (() -> Void)? = nil, @ViewBuilder faces: () -> Faces) {
        self.primary = primary
        self.warning = warning
        self.secondary = secondary
        self.action = action
        self.faces = faces()
    }

    public var body: some View {
        if let action {
            Button(action: action) { row(chevron: true) }
                .buttonStyle(PressScale())
        } else {
            row(chevron: false)
        }
    }

    private func row(chevron: Bool) -> some View {
        HStack(spacing: hasFaces ? 10 : 0) {
            if hasFaces { HStack(spacing: -8) { faces } }
            VStack(alignment: .leading, spacing: 1) {
                firstLine.lineLimit(1)
                if let secondary { Text(secondary).font(.footnote).foregroundStyle(Palette.secondary).lineLimit(1) }
            }
            Spacer(minLength: 8)
            if chevron {
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    private var firstLine: Text {
        let lead = Text(primary).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
        guard let warning else { return lead }
        return lead + Text(" · \(warning)").font(.subheadline.weight(.semibold)).foregroundStyle(Palette.attention)
    }
}

extension SummaryRow where Faces == EmptyView {
    public init(primary: String, warning: String? = nil, secondary: String? = nil, action: (() -> Void)? = nil) {
        self.init(primary: primary, warning: warning, secondary: secondary, action: action, faces: { EmptyView() })
        hasFaces = false
    }
}

/// The dot before a state line or a row's subtitle.
public enum PageStatusDot {
    case ok, attention, off

    var color: Color {
        switch self {
        case .ok: return Palette.added
        case .attention: return Palette.attention
        case .off: return Palette.tertiary
        }
    }
}

/// A state line: an 8 pt dot, 6 pt gap, `.subheadline` secondary. `.attention` turns the text attention colour too.
public struct PageStatus: View {
    let text: String
    let dot: PageStatusDot?

    public init(_ text: String, dot: PageStatusDot? = nil) {
        self.text = text
        self.dot = dot
    }

    public var body: some View {
        HStack(spacing: 6) {
            if let dot { Circle().fill(dot.color).frame(width: 8, height: 8).accessibilityHidden(true) }
            Text(text).font(.subheadline).foregroundStyle(dot == .attention ? Palette.attention : Palette.secondary).lineLimit(1)
        }
    }
}

/// Two equal action pills side by side (Message / Pause), under the header. Primary is ink, secondary is panel.
public struct PagePillPair: View {
    public struct Item {
        let title: String
        let systemImage: String?
        let action: () -> Void

        public init(_ title: String, systemImage: String? = nil, action: @escaping () -> Void) {
            self.title = title
            self.systemImage = systemImage
            self.action = action
        }
    }

    let primary: Item
    let secondary: Item
    /// False when something else on the page holds the one filled button (an alert's action): both pills are plain then.
    let primaryFilled: Bool

    public init(primary: Item, secondary: Item, primaryFilled: Bool = true) {
        self.primary = primary
        self.secondary = secondary
        self.primaryFilled = primaryFilled
    }

    public var body: some View {
        HStack(spacing: 10) {
            primaryFilled ? pill(primary, fill: Palette.text, ink: Palette.background) : pill(primary, fill: Palette.bubbleAgent, ink: Palette.text)
            pill(secondary, fill: Palette.bubbleAgent, ink: Palette.text)
        }
    }

    private func pill(_ item: Item, fill: Color, ink: Color) -> some View {
        Button(action: item.action) {
            HStack(spacing: 7) {
                if let image = item.systemImage { Image(systemName: image).font(.system(size: 14, weight: .semibold)) }
                Text(item.title).lineLimit(1)
            }
            .font(.callout.weight(.semibold))
            .foregroundStyle(ink)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 12)
            .background(fill, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
    }
}

/// A problem block, the first thing under the header: panel fill, an attention icon, a title and detail, and the
/// button under the text (ink when `prominent`, grey otherwise).
public struct PageAlert: View {
    public struct Action {
        let title: String
        let prominent: Bool
        let run: () -> Void

        public init(_ title: String, prominent: Bool = true, run: @escaping () -> Void) {
            self.title = title
            self.prominent = prominent
            self.run = run
        }
    }

    let systemImage: String
    let title: String
    let detail: String
    let action: Action?

    public init(systemImage: String = "exclamationmark.triangle.fill", title: String, detail: String, action: Action? = nil) {
        self.systemImage = systemImage
        self.title = title
        self.detail = detail
        self.action = action
    }

    public var body: some View {
        HStack(alignment: .top, spacing: 11) {
            Image(systemName: systemImage).font(.system(size: 17)).foregroundStyle(Palette.attention).padding(.top, 1)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
                if !detail.isEmpty { Text(detail).font(.subheadline).foregroundStyle(Palette.secondary) }
                if let action {
                    Button(action: action.run) {
                        Text(action.title)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(action.prominent ? Palette.background : Palette.text)
                            .padding(.horizontal, 15)
                            .padding(.vertical, 8)
                            .background(action.prominent ? Palette.text : Palette.bubbleUser, in: Capsule())
                            .contentShape(Capsule())
                    }
                    .buttonStyle(PressScale())
                    .padding(.top, 8)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(14)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .accessibilityElement(children: .contain)
    }
}
