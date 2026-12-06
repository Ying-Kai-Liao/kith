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
                SettingRow("Share usage analytics", icon: "chart.bar") {
                    HStack(spacing: 4) {
                        IconButton("About usage analytics", systemImage: "info.circle") { aboutAnalytics = true }
                        Toggle(isOn: Binding(get: { analyticsEnabled }, set: { Analytics.shared.setEnabled($0) })) { EmptyView() }
                            .toggleStyle(.kithGreen)
                            .labelsHidden()
                            .accessibilityLabel("Share usage analytics")
                    }
                }
                PageFooter("Which features you use, never your messages, code or files. Helps spot bugs sooner and make Kith better.")
            }
            PageSection("Links") {
                SettingToggleRow("Show link pictures", icon: "photo", isOn: $showLinkPictures)
                PageFooter("Kith loads a picture from each news link. The site sees your IP address, just as when you open the link.")
            }
        }
        .page("Privacy", pushed: true)
        .kithSheet(isPresented: $aboutAnalytics) { AnalyticsSheet() }
    }
}
