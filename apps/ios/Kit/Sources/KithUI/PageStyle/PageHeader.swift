import KithKit
import SwiftUI

/// The big identity header of a hub page: picture, name, context line, optional action pills.
/// It scrolls with the page; it is not a navigation title. The caller sizes `picture` (agent face 56, no tile).
public struct IdentityHeader<Picture: View, Context: View, Actions: View>: View {
    let name: String
    @ViewBuilder let picture: Picture
    @ViewBuilder let context: Context
    @ViewBuilder let actions: Actions
    let top: CGFloat

    public init(name: String, top: CGFloat = 28, @ViewBuilder picture: () -> Picture, @ViewBuilder context: () -> Context, @ViewBuilder actions: () -> Actions) {
        self.name = name
        self.top = top
        self.picture = picture()
        self.context = context()
        self.actions = actions()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 10) {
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
    public init(name: String, top: CGFloat = 28, @ViewBuilder picture: () -> Picture, @ViewBuilder context: () -> Context) {
        self.init(name: name, top: top, picture: picture, context: context, actions: { EmptyView() })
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

/// The summary row under the header: up to three faces or logos (26 pt each, passed in) overlapping by 8,
/// two lines, a chevron. The whole row is the button.
public struct SummaryRow<Faces: View>: View {
    let primary: String
    let secondary: String
    let action: () -> Void
    @ViewBuilder let faces: Faces

    public init(primary: String, secondary: String, action: @escaping () -> Void, @ViewBuilder faces: () -> Faces) {
        self.primary = primary
        self.secondary = secondary
        self.action = action
        self.faces = faces()
    }

    public var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                HStack(spacing: -8) { faces }
                VStack(alignment: .leading, spacing: 1) {
                    Text(primary).font(.caption).foregroundStyle(Palette.secondary).lineLimit(1)
                    Text(secondary).font(.caption).foregroundStyle(Palette.secondary).lineLimit(1)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityElement(children: .combine)
    }
}
