import KithKit
import KithUI
import SwiftUI

/// The My code button (the board's qrcode glyph in a circle): opens Add people on My code. The You page places it (top left); until then it shows wherever the
/// slot is placed. Hidden when there is no account to show a code for.
struct AccountShareSlot: View {
    @Environment(AppStore.self) private var app

    var body: some View {
        if app.canAddPeople {
            Button { app.openAddPeople(tab: .code) } label: {
                Image(systemName: "qrcode")
                    .font(.system(size: 17, weight: .medium)).foregroundStyle(Palette.ink)
                    .frame(width: 40, height: 40)
                    .background(Palette.panel, in: Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("My code"))
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
