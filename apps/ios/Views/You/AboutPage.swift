import KithKit
import KithUI
import SwiftUI

/// You › About: the version, where the code lives, the licenses, and Start over at the foot.
struct AboutPage: View {
    @Environment(AppStore.self) private var app
    @Environment(\.openURL) private var openURL
    @State private var showLicenses = false
    @State private var confirmStartOver = false

    var body: some View {
        PageScroll {
            PageSection("Kith") {
                SettingRow("App version", icon: "info.circle") {
                    Text(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")
                        .font(.subheadline).foregroundStyle(Palette.secondary)
                }
                Button { openURL(URL(string: "https://github.com/Ying-Kai-Liao/kith")!) } label: {
                    SettingRow("Source code", icon: "chevron.left.forwardslash.chevron.right") { chevron }
                }
                .buttonStyle(PageRowPressStyle())
                Button { showLicenses = true } label: {
                    SettingRow("Open-source licenses", icon: "doc.text") { chevron }
                }
                .buttonStyle(PageRowPressStyle())
            }
            Button { confirmStartOver = true } label: {
                Text("Start over…")
                    .font(.body.weight(.medium))
                    .foregroundStyle(Palette.danger)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PageRowPressStyle())
        }
        .kithDialog("Start over?", isPresented: $confirmStartOver,
                    message: "Signs out of every account and forgets every computer on this iPhone, then shows the welcome again. Your computers keep their bots and chats; pair again to use them.") { // pronoun-ok: about bots, agents or things
            [DialogAction("Start over", destructive: true) { Task { await app.startOver() } }]
        }
        .page("About", pushed: true)
        .kithSheet(isPresented: $showLicenses) { LicensesSheet() }
    }

    private var chevron: some View {
        Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
    }
}
