import KithKit
import SwiftUI

/// A glance card: a top view (a number, faces, a sparkline), a title and a status.
public struct GlanceCard<Top: View>: View {
    let title: String
    let status: String
    /// 128 in a carousel; nil shares the row's width.
    var width: CGFloat?
    let action: () -> Void
    @ViewBuilder let top: Top
    @State private var hovering = false

    public init(title: String, status: String, width: CGFloat? = nil, action: @escaping () -> Void, @ViewBuilder top: () -> Top) {
        self.title = title
        self.status = status
        self.width = width
        self.action = action
        self.top = top()
    }

    public var body: some View {
        Button(action: action) {
            VStack(spacing: 12) {
                top
                VStack(spacing: 2) {
                    Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                    Text(status).font(.caption).foregroundStyle(Palette.secondary).lineLimit(1)
                }
            }
            .frame(maxWidth: width == nil ? .infinity : nil)
            .frame(width: width)
            .padding(.vertical, 18)
            .padding(.horizontal, 10)
            .background(Palette.bubbleAgent.opacity(hovering ? 0.8 : 0.45), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        }
        .buttonStyle(PressScale())
        .onHover { h in withAnimation(Motion.hover) { hovering = h } }
    }
}

/// Three or fewer cards share the width equally and don't scroll.
public struct GlanceCards<Content: View>: View {
    @ViewBuilder let content: Content

    public init(@ViewBuilder content: () -> Content) { self.content = content() }

    public var body: some View {
        HStack(alignment: .top, spacing: 10) { content }
    }
}

/// More than three cards: a horizontal scroller, bled into the gutter so cards start on the text edge.
public struct PageCardCarousel<Content: View>: View {
    @Environment(\.pageGutter) private var gutter
    @ViewBuilder let content: Content

    public init(@ViewBuilder content: () -> Content) { self.content = content() }

    public var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            LazyHStack(alignment: .top, spacing: 10) { content }
                .padding(.horizontal, gutter)
        }
        .padding(.horizontal, -gutter)
    }
}

extension PageLayout {
    /// A card's width inside a `PageCardCarousel`.
    public static let carouselCardWidth: CGFloat = 128
}
