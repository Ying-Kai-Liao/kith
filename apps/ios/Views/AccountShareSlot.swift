import KithKit
import KithUI
import SwiftUI

/// The My code button (the board's qrcode glyph in a circle): opens Add people on My code. The You page places it (top left); until then it shows wherever the
/// slot is placed. Hidden when there is no account to show a code for.
struct AccountShareSlot: View {
    enum Style { case glyph, labelled }

    @Environment(AppStore.self) private var app
    /// The glyph circle sits beside the face (You page); `.labelled` is the capsule for a bare list (Settings).
    var style: Style = .glyph

    var body: some View {
        if app.canAddPeople {
            Button { app.openAddPeople(tab: .code) } label: {
                switch style {
                case .glyph:
                    Image(systemName: "qrcode")
                        .font(.system(size: 17, weight: .medium)).foregroundStyle(Palette.ink)
                        .frame(width: 40, height: 40)
                        .background(Palette.panel, in: Circle())
                case .labelled:
                    Label("My code", systemImage: "qrcode")
                        .font(.body.weight(.medium)).foregroundStyle(Palette.ink)
                        .padding(.horizontal, 16).frame(minHeight: 40)
                        .background(Palette.panel, in: Capsule())
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("My code"))
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
