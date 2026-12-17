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
            PageSection("Links") {
                SettingToggleRow("Show link pictures", subtitle: "Previews for links in chats", icon: "photo", isOn: $showLinkPictures)
            }
            PageSection("Usage") {
                SettingToggleRow("Share usage analytics", subtitle: "Crashes and taps, no chats", icon: "chart.bar",
                                 isOn: Binding(get: { analyticsEnabled }, set: { Analytics.shared.setEnabled($0) }))
                analyticsFooter
            }
        }
        .kithSheet(isPresented: $aboutAnalytics) { AnalyticsSheet() }
    }

    /// The footer ends with a tappable "What's sent" that opens the same sheet Settings uses.
    private var analyticsFooter: some View {
        var text = AttributedString("")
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
