#if DEBUG
import KithKit
import SwiftUI

/// The `-kithDemoScreens page-kit` shot: every page-style component with fixed sample content.
public struct PageKitGallery: View {
    public init() {}

    public var body: some View {
        PageScroll {
            IdentityHeader(name: "Ada") {
                BotAvatar(portrait: nil, id: "ada", size: 56)
            } context: {
                PageContextMenu(text: "On Kai's Mac") { Button("Kai's Mac") {} }
            } actions: {
                HStack(spacing: 8) {
                    PagePill(title: "Message", systemImage: "bubble.left") {}
                    PagePill(title: "Call", systemImage: "phone") {}
                }
            }
            SummaryRow(primary: "3 installed", warning: "1 needs you", secondary: "Connectors & skills", action: {}) {
                ForEach(["Notion", "Linear", "GitHub"], id: \.self) { n in
                    ServiceLogo(website: nil, name: n, size: 26)
                        .padding(2)
                        .background(Circle().fill(Palette.background))
                }
            }
            PageSection("Today", accessory: { PageSeeAll {} }) {
                GlanceCards {
                    GlanceCard(title: "Spent", status: "Under limit", action: {}) { number("$4") }
                    GlanceCard(title: "Chats", status: "2 waiting", action: {}) { number("7") }
                    GlanceCard(title: "Routines", status: "Next at 9", action: {}) {
                        Image(systemName: "clock").font(.title2).foregroundStyle(Palette.text).frame(height: 40)
                    }
                }
            }
            PageSection("Agents", accessory: { PageSectionCount(text: "5") }) {
                PageCardCarousel {
                    ForEach(["Ada", "Remy", "Pip", "Coder", "Video"], id: \.self) { n in
                        GlanceCard(title: n, status: "Installed", width: PageLayout.carouselCardWidth, action: {}) {
                            BotAvatar(portrait: nil, id: n.lowercased(), size: 48)
                        }
                    }
                }
            }
            PageSection("Rows") {
                PageGrid {
                    PageRow(title: "Notion", subtitle: "Pages and databases", trailing: .pill("Add", action: {})) { ServiceLogo(website: nil, name: "Notion") }
                    PageRow(title: "Linear", subtitle: "Issues and projects", trailing: .done(label: "Added"), open: {}) { ServiceLogo(website: nil, name: "Linear") }
                    PageRow(title: "Morning brief", subtitle: "Weekdays at 8:00", trailing: .busy, open: {}) { TileIcon(systemName: "sun.max") }
                    PageRow(title: "Remy", subtitle: "Working on the invoice", trailing: .text("2m"), open: {}) { BotAvatar(portrait: nil, id: "remy", size: 46) }
                    PageRow(title: "Settings", subtitle: "Keys and access", trailing: .chevron, open: {}) { TileIcon(systemName: "gearshape") }
                    PageRow(title: "Kai's Mac", subtitle: "Online", dot: .ok, open: {}) { TileIcon(systemName: "desktopcomputer") }
                    PageRow(title: "Mac mini", subtitle: "Needs you", warning: true, dot: .attention, open: {}) { TileIcon(systemName: "macmini") }
                    PageRow(title: "Rex", subtitle: "Paused", trailing: .chevron, dimmed: true, dot: .off, open: {}) { BotAvatar(portrait: nil, id: "rex", size: 46) }
                    PageRow(title: "Source code", subtitle: "github.com", trailing: .external, open: {}) { TileIcon(systemName: "chevron.left.forwardslash.chevron.right") }
                }
            }
            PageSection("Empty") { PageEmptyLine("No connectors match “zzz”.", hint: "Try a shorter name.") }
            PageSection("Loading") { PageSkeleton(rows: 2) }
            PageErrorLine("Couldn't reach the Mac.", retry: {})
            PageErrorState("Couldn't load this page.", retry: {})
            PageSection("Settings") {
                PageGrid {
                    SettingToggleRow("Schedule changes there too", subtitle: "Telegram and Discord", icon: "bell", isOn: .constant(true))
                    SettingToggleRow("Live Activities", icon: "dot.radiowaves.left.and.right", isOn: .constant(false))
                    SettingMenuRow("Appearance", icon: "circle.lefthalf.filled", selection: .constant(0), options: [(0, "System"), (1, "Dark")])
                    SettingRow("Version", icon: "info.circle") { Text("0.1.4").font(.subheadline).foregroundStyle(Palette.secondary) }
                }
            }
            PageEndButton("Sign out", role: .destructive, confirm: (title: "Sign out?", message: "You can sign back in any time.", action: "Sign out")) {}
            PageFooter("Connectors come from the MCP Registry; some are hidden.")
        }
    }

    private func number(_ text: String) -> some View {
        Text(text).font(.title.weight(.semibold)).foregroundStyle(Palette.text).frame(height: 40)
    }
}

/// An `InnerPage` with fixed content, one per shape of the v5 shell: `.pushed` (Back "You", a create "+", a summary
/// line), `.root` (a sheet's first page with Close), `.thing` (the 64 pt header, status dot, pill pair, alert, meters,
/// end button with confirm), `.times` (time tiles under a picture section) and `.states` (empty, error, loading).
public struct InnerPageGallery: View {
    public enum Kind { case pushed, root, thing, times, states }

    let kind: Kind
    let computers: Int

    public init(_ kind: Kind = .pushed, computers: Int = 2) {
        self.kind = kind
        self.computers = computers
    }

    private var hosts: [Computer] {
        (0..<computers).map { Computer(id: "c\($0)", name: $0 == 0 ? "Kai's Mac" : "Mac mini", signKey: "") }
    }

    public var body: some View {
        switch kind {
        case .pushed, .root: listPage
        case .thing: thingPage
        case .times: timesPage
        case .states: statesPage
        }
    }

    private var listPage: some View {
        InnerPage("Routines", root: kind == .root, back: "You", create: (label: "New routine", action: {})) {
            TileIcon(systemName: "clock").frame(width: 36, height: 36)
        } context: {
            ComputerContextMenu(hostName: "Kai's Mac", computers: hosts) { _ in }
        } content: {
            PageSection("Morning") {
                PageGrid {
                    PageRow(title: "Morning brief", subtitle: "Weekdays at 8:00", trailing: .chevron, open: {}) { TileIcon(systemName: "sun.max") }
                }
            }
        }
        .summary { SummaryRow(primary: "3 routines", warning: "1 failed", secondary: "Next at 9:00", faces: { EmptyView() }) }
    }

    private var thingPage: some View {
        InnerPage("Mac mini", back: "Computers", thing: true) {
            TileIcon(systemName: "macmini", size: 64)
        } context: {
            PageStatus("Needs attention", dot: .attention)
        } content: {
            PageSection("Right now") {
                PageGrid {
                    PageMeterRow(title: "Memory", value: "13 of 16 GB", fraction: 0.82, detail: "Almost full") { TileIcon(systemName: "memorychip") }
                    PageMeterRow(title: "Disk", value: "120 of 500 GB", fraction: 0.24) { TileIcon(systemName: "internaldrive") }
                }
            }
            PageSection("On this iPhone") {
                PageGrid {
                    SettingToggleRow("Notifications", subtitle: "From this Mac", icon: "bell", isOn: .constant(true))
                }
            }
            PageFooter("Revoking stops this iPhone from reaching the Mac.")
            PageEndButton("Revoke this iPhone's access", role: .destructive, confirm: (title: "Revoke access?", message: "This iPhone stops seeing the Mac until it pairs again.", action: "Revoke")) {}
        }
        .actions { PagePillPair(primary: .init("Show screen", systemImage: "display") {}, secondary: .init("Voice chat", systemImage: "waveform") {}) }
        .alert { PageAlert(title: "Memory is nearly full", detail: "Close a few things so agents keep running.", action: .init("Show processes") {}) }
        .menu {
            Button("Reconnect") {}
            Button("Rename") {}
        }
    }

    private var timesPage: some View {
        InnerPage("Routines", back: "You", create: (label: "New routine", action: {})) {
            TileIcon(systemName: "clock").frame(width: 36, height: 36)
        } context: {
            PageContextLine("On Kai's Mac")
        } content: {
            PageSection("Ada", picture: { BotAvatar(portrait: nil, id: "ada", size: 26) }) {
                PageGrid {
                    PageRow(title: "Morning brief", subtitle: "Weekdays", trailing: .chevron, open: {}) { TimeTile(big: "8:00", top: "Mon-Fri") }
                    PageRow(title: "Weekly review", subtitle: "Paused", trailing: .chevron, dimmed: true, open: {}) { TimeTile(big: "17:00", top: "Fri", dimmed: true) }
                }
            }
            PageSection("Remy", picture: { BotAvatar(portrait: nil, id: "remy", size: 26) }) {
                PageGrid {
                    PageRow(title: "Invoices", subtitle: "Every day", trailing: .busy, open: {}) { TimeTile(big: "9:30", top: "Daily") }
                }
            }
            PageSection("A 64 pt tile") { TimeTile(big: "8:00", top: "Mon-Fri", size: 64) }
        }
    }

    private var statesPage: some View {
        InnerPage("Hidden agents", back: "You") {
            TileIcon(systemName: "eye.slash").frame(width: 36, height: 36)
        } context: {
            PageContextLine("This iPhone")
        } content: {
            PageSection("Empty") { PageEmptyLine("No hidden agents.", hint: "Agents you hide show up here.") }
            PageSection("Loading") { PageSkeleton(rows: 2) }
            PageSection("Error") { PageErrorState("Couldn't read the list.", retry: {}) }
        }
    }
}
#endif
