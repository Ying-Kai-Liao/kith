import KithKit
import SwiftUI

/// The browsable page frame from the designer's Page style (DESIGN.md): a scroll view on the ground, blocks 28 apart,
/// gutter 20 on a phone and 44 from 700 pt wide, content at most 980 wide and centred.
struct PageScroll<Content: View>: View {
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
        .background(Palette.background)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }
}

/// The catalogue pages' search: a 38 pt capsule on the panel fill, with a clear button while there is text.
struct CapsuleSearchField: View {
    let prompt: String
    @Binding var text: String
    var onSubmit: () -> Void = {}
    var onClear: () -> Void = {}

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.secondary)
            TextField(prompt, text: $text)
                .textFieldStyle(.plain)
                .plainTextInput()
                .onSubmit(onSubmit)
            if !text.isEmpty {
                Button {
                    text = ""
                    onClear()
                } label: {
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
struct RowPressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(Palette.bubbleAgent.opacity(configuration.isPressed ? 0.6 : 0),
                        in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .animation(Motion.hover, value: configuration.isPressed)
    }
}
