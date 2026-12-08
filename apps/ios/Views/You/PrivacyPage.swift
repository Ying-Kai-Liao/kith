import KithKit
import KithUI
import SwiftUI

/// You › Privacy: where things live, and the two things Kith may send out or load on its own.
struct PrivacyPage: View {
    @AppStorage(Analytics.enabledKey) private var analyticsEnabled = true
    @AppStorage(LinkPreview.enabledKey) private var showLinkPictures = true
    @State private var aboutAnalytics = false

    var body: some View {
        InnerPage("Privacy", back: "You") {
            TileIcon(systemName: "hand.raised").frame(width: 36, height: 36)
        } context: {
            EmptyView()
        } content: {
            PageSection("Where things live") {
                PageGrid {
                    PageRow(title: "Chats and memory", subtitle: "On your Macs") { TileIcon(systemName: "bubble.left.and.bubble.right") }
                    PageRow(title: "Keys", subtitle: "In each Mac's Keychain or 1Password", shorter: ["Keychain or 1Password"]) { TileIcon(systemName: "key") }
                    PageRow(title: "Your account", subtitle: "A sign-in only, in Kith's cloud", shorter: ["A sign-in only"]) { TileIcon(systemName: "lock") }
                }
            }
            PageSection("Usage") {
                SettingToggleRow("Share usage analytics", icon: "chart.bar",
                                 isOn: Binding(get: { analyticsEnabled }, set: { Analytics.shared.setEnabled($0) }))
                analyticsFooter
            }
            PageSection("Links") {
                SettingToggleRow("Show link pictures", icon: "photo", isOn: $showLinkPictures)
                PageFooter("Kith loads a picture from each news link. The site sees your IP address, just as when you open the link.")
            }
        }
        .kithSheet(isPresented: $aboutAnalytics) { AnalyticsSheet() }
    }

    /// The footer ends with a tappable "What's sent" that opens the same sheet Settings uses.
    private var analyticsFooter: some View {
        var text = AttributedString("Which features you use, never your messages, code or files. Helps spot bugs sooner and make Kith better. ")
        var link = AttributedString("What's sent")
        link.link = URL(string: "kith://whats-sent")
        link.underlineStyle = .single
        text.append(link)
        return Text(text).font(.footnote).foregroundStyle(Palette.tertiary).tint(Palette.text).padding(.leading, 4)
            .environment(\.openURL, OpenURLAction { _ in
                aboutAnalytics = true
                return .handled
            })
    }
}
