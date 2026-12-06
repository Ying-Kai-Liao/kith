import KithKit
import KithUI
import SwiftUI

/// The My code button: opens Add people on My code. The You page places it (top left); until then it shows wherever the
/// slot is placed. Hidden when there is no account to show a code for.
struct AccountShareSlot: View {
    @Environment(AppStore.self) private var app

    var body: some View {
        if app.canAddPeople {
            Button { app.openAddPeople(tab: .code) } label: {
                Label("My code", systemImage: "qrcode")
                    .font(.body.weight(.medium)).foregroundStyle(Palette.ink)
                    .padding(.horizontal, 16).frame(minHeight: 40)
                    .background(Palette.panel, in: Capsule())
            }
            .buttonStyle(.plain)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
