import KithKit
import KithUI
import SwiftUI

/// You › Privacy: the two things Kith may send out or load on its own.
struct PrivacyPage: View {
    @AppStorage(Analytics.enabledKey) private var analyticsEnabled = true
    @AppStorage(LinkPreview.enabledKey) private var showLinkPictures = true
    @State private var aboutAnalytics = false

    var body: some View {
        PageScroll {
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
        .page("Privacy", pushed: true)
        .kithSheet(isPresented: $aboutAnalytics) { AnalyticsSheet() }
    }

    /// The footer ends with a tappable "What's sent" that opens the same sheet Settings uses.
    private var analyticsFooter: some View {
        var text = AttributedString("Which features you use, never your messages, code or files. Helps spot bugs sooner and make Kith better. ")
        var link = AttributedString("What's sent")
        link.link = URL(string: "kith://whats-sent")
        link.underlineStyle = .single
        text.append(link)
        return Text(text).font(.footnote).foregroundStyle(Palette.tertiary).padding(.leading, 4)
            .environment(\.openURL, OpenURLAction { _ in
                aboutAnalytics = true
                return .handled
            })
    }
}
