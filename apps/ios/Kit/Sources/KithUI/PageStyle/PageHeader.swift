import KithKit
import SwiftUI

/// The big identity header of a hub page: picture, name, context line, optional action pills.
/// It scrolls with the page; it is not a navigation title. The caller sizes `picture` (agent face 56, no tile).
struct IdentityHeader<Picture: View, Context: View, Actions: View>: View {
    let name: String
    @ViewBuilder let picture: Picture
    @ViewBuilder let context: Context
    @ViewBuilder let actions: Actions

    var body: some View {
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
        .padding(.top, 28)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension IdentityHeader where Actions == EmptyView {
    init(name: String, @ViewBuilder picture: () -> Picture, @ViewBuilder context: () -> Context) {
        self.init(name: name, picture: picture, context: context, actions: { EmptyView() })
    }
}

/// The header's context line.
struct PageContextLine: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
    }
}

/// The context line as a menu: the text and a small chevron.
struct PageContextMenu<MenuContent: View>: View {
    let text: String
    @ViewBuilder let menu: MenuContent

    var body: some View {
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
struct PagePill: View {
    let title: String
    var systemImage: String?
    let action: () -> Void

    var body: some View {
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
struct SummaryRow<Faces: View>: View {
    let primary: String
    let secondary: String
    let action: () -> Void
    @ViewBuilder let faces: Faces

    var body: some View {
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
