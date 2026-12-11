import KithKit
import KithUI
import SwiftUI

/// You › About: the version, where the code lives, the licenses, and Start over at the foot.
struct AboutPage: View {
    @Environment(AppStore.self) private var app
    @Environment(\.openURL) private var openURL
    @State private var showLicenses = false

    private var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? ""
        guard !short.isEmpty else { return "" }
        guard let build = info?["CFBundleVersion"] as? String, !build.isEmpty else { return "Version \(short)" }
        return "Version \(short) (\(build))"
    }

    var body: some View {
        InnerPage("Kith", back: "You", thing: true) {
            appIcon
        } context: {
            if !version.isEmpty { PageContextLine(version) }
        } content: {
            PageGrid {
                PageRow(title: "Source code", subtitle: "github.com/Ying-Kai-Liao/kith", trailing: .external, open: {
                    openURL(URL(string: "https://github.com/Ying-Kai-Liao/kith")!)
                }) { TileIcon(systemName: "chevron.left.forwardslash.chevron.right") }
                PageRow(title: "Open-source licenses", subtitle: LicensesSheet.packageCount.map { "\($0) packages" } ?? "", trailing: .chevron, open: { showLicenses = true }) {
                    TileIcon(systemName: "scroll")
                }
            }
            PageEndButton("Start over…", role: .destructive,
                          confirm: (title: "Start over?",
                                    message: "Signs out of every account and forgets every computer on this iPhone, then shows the welcome again. Your computers keep their bots and chats; pair again to use them.", // pronoun-ok: about bots, agents or things
                                    action: "Start over")) {
                Task { await app.startOver() }
            }
        }
        .kithSheet(isPresented: $showLicenses) { LicensesSheet() }
    }

    /// The home-screen icon at 64 pt; a tile when the bundle has none to show.
    @ViewBuilder private var appIcon: some View {
        if let icon = UIImage(named: "AppIcon60x60") {
            Image(uiImage: icon).resizable().frame(width: 64, height: 64)
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                // A white icon has no edge against the light page.
                .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Palette.ink.opacity(0.08), lineWidth: 1))
        } else {
            TileIcon(systemName: "app", size: 64)
        }
    }
}
