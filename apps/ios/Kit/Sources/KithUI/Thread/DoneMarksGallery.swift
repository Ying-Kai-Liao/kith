#if DEBUG
import KithKit
import SwiftUI

/// The `-kithDemoScreens done-marks` shot: every place a finished state shows the done mark, in one scroll.
/// The folds, the block pill and the page row are the real views. The sheets' done lines are rebuilt here from the
/// same Label code (their views need a store), so a change to the mark shows in all of them.
public struct DoneMarksGallery: View {
    @Environment(\.colorScheme) private var scheme
    public init() {}

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                group("Tool fold") {
                    FoldedCard(fold: CardFold(ok: true, text: "Allowed npm test"), time: "9:41") { EmptyView() }
                    FoldedCard(fold: CardFold(ok: false, text: "Not now · Linear access"), time: "9:42") { EmptyView() }
                }
                group("Routine fold") {
                    FoldedRichCard(fold: .init(text: "Morning brief · 8:00", trailing: "Today", opens: true, done: true), open: {})
                    FoldedRichCard(fold: .init(text: "Weekly review · Fri", trailing: "Fri", opens: false, done: false), open: {})
                }
                group("Block pill") {
                    BlockPill(check: true, lead: "You picked", bold: "Tuesday", time: "9:41")
                }
                group("Ask folded") {
                    HStack(spacing: 8) {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(Palette.positive)
                        Text("Use the staging database").kithText(.secondary).foregroundStyle(Palette.ink).lineLimit(1)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 14)
                    .frame(minHeight: 44)
                    .background(AgentTint.resolve(nil).a.opacity(scheme == .dark ? 0.26 : 0.14), in: Capsule())
                }
                group("Invite sheet") {
                    CardSection {
                        Label("Shared with Lee.", systemImage: "checkmark.circle").foregroundStyle(Palette.text)
                    }
                }
                group("Member invite sheet") {
                    CardSection {
                        Label("Asked Kai to let Lee in.", systemImage: "checkmark.circle").foregroundStyle(Palette.text)
                            .frame(minHeight: 44, alignment: .leading)
                    }
                }
                group("Connector sheet") {
                    CardSection {
                        Label("Connected", systemImage: "checkmark.circle.fill").foregroundStyle(Palette.added)
                    }
                }
                group("Setup terminal") {
                    HStack(spacing: 8) {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(Palette.added)
                        Text("Finished.").foregroundStyle(Palette.secondary)
                        Spacer(minLength: 0)
                    }
                }
                group("Page row") {
                    PageRow(title: "Linear", subtitle: "Issues and projects", trailing: .done(label: "Added"), open: {}) { ServiceLogo(website: nil, name: "Linear") }
                }
            }
            .padding(16)
        }
        .background(Palette.background)
    }

    private func group<Content: View>(_ title: String, @ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).kithText(.label).foregroundStyle(Palette.muted)
            content()
        }
    }
}
#endif
