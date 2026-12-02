import KithKit
import SwiftUI

// The Page style's numbers (designer's DESIGN.md), kept local to Work until the shared PageStyle views land; each of
// these is a drop-in for its shared twin.

/// The page frame: a transparent scroll view (the sky behind it shows; the home draws it under the tabs, a pushed page adds its own), blocks 28 apart, gutter 20 on a phone and 44 from 700 pt wide,
/// content at most 980 wide and centred.
struct WorkPageScroll<Content: View>: View {
    @ViewBuilder let content: Content
    @State private var width: CGFloat = 0

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) { content }
                .padding(.horizontal, width >= 700 ? 44 : 20)
                .padding(.vertical, 20)
                .frame(maxWidth: 980)
                .frame(maxWidth: .infinity)
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }
}

/// A titled section with no container: a `.headline` title and an optional view on its baseline at the right.
struct WorkTitledSection<Trailing: View, Content: View>: View {
    let title: String
    @ViewBuilder let trailing: Trailing
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(.headline).foregroundStyle(Palette.text).padding(.leading, 4)
                Spacer(minLength: 8)
                trailing
            }
            content
        }
    }
}

extension WorkTitledSection where Trailing == EmptyView {
    init(title: String, @ViewBuilder content: () -> Content) {
        self.init(title: title, trailing: { EmptyView() }, content: content)
    }
}

/// One column on a phone, more when wide.
struct WorkItemGrid<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 300), spacing: 10)], spacing: 4) { content }
    }
}

/// A 38 pt capsule search on the panel fill, with a clear button while there is text.
struct WorkSearchField: View {
    let prompt: String
    @Binding var text: String

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.secondary)
            TextField(prompt, text: $text)
                .textFieldStyle(.plain)
                .plainTextInput()
            if !text.isEmpty {
                Button { text = "" } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(Palette.tertiary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .padding(.horizontal, 14)
        .frame(height: 38)
        .background(Palette.bubbleAgent, in: Capsule())
    }
}

/// A whole row that opens something: the panel fill at 60% while pressed.
struct WorkRowPressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(Palette.bubbleAgent.opacity(configuration.isPressed ? 0.6 : 0),
                        in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .animation(Motion.hover, value: configuration.isPressed)
    }
}

/// Placeholder rows while Work loads, shaped like the real ones.
struct WorkSkeleton: View {
    var body: some View {
        WorkItemGrid {
            ForEach(0..<4, id: \.self) { _ in
                HStack(spacing: 14) {
                    RoundedRectangle(cornerRadius: 12, style: .continuous).frame(width: 46, height: 46)
                    VStack(alignment: .leading, spacing: 8) {
                        Capsule().frame(width: 120, height: 12)
                        Capsule().frame(width: 190, height: 10)
                    }
                    Spacer()
                }
                .foregroundStyle(Palette.bubbleAgent)
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
            }
        }
        // A phase animator, not a repeating animation on the container: that would repeat every layout change too.
        .phaseAnimator([1.0, 0.5]) { content, opacity in
            content.opacity(opacity)
        } animation: { _ in
            .easeInOut(duration: 0.9)
        }
    }
}
