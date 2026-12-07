import KithKit
import KithUI
import SwiftUI

/// The My code button (the board's qrcode glyph in a circle): opens Add people on My code. The You page places it (top left); until then it shows wherever the
/// slot is placed. Hidden when there is no account to show a code for.
struct AccountShareSlot: View {
    enum Style { case glyph, labelled }

    @Environment(AppStore.self) private var app
    /// `.glyph` is the bare IconButton beside the You sheet's Close X; `.labelled` is the capsule for a bare list (Settings).
    var style: Style = .glyph

    var body: some View {
        if app.canAddPeople {
            switch style {
            case .glyph:
                // The same IconButton as the You sheet's Close X, so the two read as one pair.
                IconButton("My code", systemImage: "qrcode") { app.openAddPeople(tab: .code) }
                    .frame(maxWidth: .infinity, alignment: .leading)
            case .labelled:
                Button { app.openAddPeople(tab: .code) } label: {
                    Label("My code", systemImage: "qrcode")
                        .font(.body.weight(.medium)).foregroundStyle(Palette.ink)
                        .padding(.horizontal, 16).frame(minHeight: 40)
                        .background(Palette.panel, in: Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("My code"))
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}
