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
            SummaryRow(primary: "3 installed", secondary: "Connectors & skills", action: {}) {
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
                }
            }
            PageSection("Empty") { PageEmptyLine("No connectors match “zzz”.") }
            PageSection("Loading") { PageSkeleton(rows: 2) }
            PageErrorLine("Couldn't reach the Mac.", retry: {})
            PageSection("Settings") {
                PageGrid {
                    SettingToggleRow("Schedule changes there too", icon: "bell", isOn: .constant(true))
                    SettingMenuRow("Appearance", icon: "circle.lefthalf.filled", selection: .constant(0), options: [(0, "System"), (1, "Dark")])
                    SettingRow("Version", icon: "info.circle") { Text("0.1.4").font(.subheadline).foregroundStyle(Palette.secondary) }
                }
            }
            PageEndButton("Sign out", role: .destructive) {}
            PageFooter("Connectors come from the MCP Registry; some are hidden.")
        }
    }

    private func number(_ text: String) -> some View {
        Text(text).font(.title.weight(.semibold)).foregroundStyle(Palette.text).frame(height: 40)
    }
}

/// An `InnerPage` with fixed content: a pushed page or a sheet's first page, with one or two computers.
public struct InnerPageGallery: View {
    let root: Bool
    let computers: Int

    public init(root: Bool = false, computers: Int = 2) {
        self.root = root
        self.computers = computers
    }

    private var hosts: [Computer] {
        (0..<computers).map { Computer(id: "c\($0)", name: $0 == 0 ? "Kai's Mac" : "Mac mini", signKey: "") }
    }

    public var body: some View {
        InnerPage("Routines", root: root) {
            TileIcon(systemName: "clock").frame(width: 36, height: 36)
        } context: {
            ComputerContextMenu(hostName: "Kai's Mac", computers: hosts) { _ in }
        } actions: {
            PagePill(title: "New routine", systemImage: "plus") {}
        } content: {
            PageSection("Morning") {
                PageGrid {
                    PageRow(title: "Morning brief", subtitle: "Weekdays at 8:00", trailing: .chevron, open: {}) { TileIcon(systemName: "sun.max") }
                }
            }
            PageEndButton("Delete all routines", role: .destructive) {}
        }
    }
}
#endif
