import KithKit
import SwiftUI

/// The page rules shared by every page in the Extensions look (DESIGN.md, "Page style").
enum PageLayout {
    static let phoneGutter: CGFloat = 20
    static let wideGutter: CGFloat = 44
    /// Pages at least this wide (iPad, Mac sheet) get the wide gutter.
    static let wideBreakpoint: CGFloat = 700
    static let maxContentWidth: CGFloat = 980

    static func gutter(forWidth width: CGFloat) -> CGFloat {
        width >= wideBreakpoint ? wideGutter : phoneGutter
    }
}

private struct PageGutterKey: EnvironmentKey {
    static let defaultValue: CGFloat = PageLayout.phoneGutter
}

extension EnvironmentValues {
    /// The current page's horizontal gutter, for carousels that bleed into it.
    var pageGutter: CGFloat {
        get { self[PageGutterKey.self] }
        set { self[PageGutterKey.self] = newValue }
    }
}

/// The page: a scroll view on the app ground with one column of blocks, 28 apart.
struct PageScroll<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        GeometryReader { proxy in
            let gutter = PageLayout.gutter(forWidth: proxy.size.width)
            ScrollView {
                VStack(alignment: .leading, spacing: 28) { content }
                    .padding(.horizontal, gutter)
                    .padding(.vertical, 20)
                    .frame(maxWidth: PageLayout.maxContentWidth + gutter * 2, alignment: .leading)
                    .frame(maxWidth: .infinity)
                    .environment(\.pageGutter, gutter)
            }
        }
        .background(Palette.background)
    }
}

/// A section's titled block: no container, no hairline. The optional accessory sits on the title's baseline.
struct PageSection<Accessory: View, Content: View>: View {
    let title: String
    @ViewBuilder let accessory: Accessory
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(.headline).foregroundStyle(Palette.text)
                Spacer(minLength: 8)
                accessory
            }
            .padding(.leading, 4)
            content
        }
    }
}

extension PageSection where Accessory == EmptyView {
    init(_ title: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.accessory = EmptyView()
        self.content = content()
    }
}

extension PageSection {
    init(_ title: String, @ViewBuilder accessory: () -> Accessory, @ViewBuilder content: () -> Content) {
        self.title = title
        self.accessory = accessory()
        self.content = content()
    }
}

/// A muted count on a section title.
struct PageSectionCount: View {
    let text: String
    var body: some View { Text(text).font(.subheadline).foregroundStyle(Palette.secondary) }
}

/// "See all ›" on a section title.
struct PageSeeAll: View {
    var label = "See all"
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 3) {
                Text(label)
                Image(systemName: "chevron.right").font(.caption.weight(.semibold))
            }
            .font(.subheadline)
            .foregroundStyle(Palette.secondary)
        }
        .buttonStyle(PressScale())
    }
}

/// One secondary sentence for an empty section ("No connectors match “x”.").
struct PageEmptyLine: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.subheadline).foregroundStyle(Palette.secondary).padding(.leading, 4)
    }
}

/// Two columns on wide screens, one on a phone.
struct PageGrid<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 300), spacing: 10)], spacing: 4) { content }
    }
}

/// One `.footnote` tertiary sentence at the end of a page.
struct PageFooter: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.footnote).foregroundStyle(Palette.tertiary).padding(.leading, 4)
    }
}

/// A page-level error: a `.footnote` danger line, always in words.
struct PageErrorLine: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.footnote).foregroundStyle(Palette.danger).padding(.leading, 4)
    }
}
