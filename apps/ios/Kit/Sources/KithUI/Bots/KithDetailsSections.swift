import KithKit
import SwiftUI

/// "2 min ago", "3 h ago", "4 d ago", or the date.
func kithAgo(_ date: Date, now: Date = .now) -> String {
    let s = max(0, now.timeIntervalSince(date))
    switch s {
    case ..<60: return "just now"
    case ..<3600: return "\(Int(s / 60)) min ago"
    case ..<86_400: return "\(Int(s / 3600)) h ago"
    case ..<(86_400 * 30): return "\(Int(s / 86_400)) d ago"
    default: return date.formatted(.dateTime.month(.abbreviated).day().year())
    }
}

func kithBytes(_ n: Int) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(n), countStyle: .file)
}

/// The package chip under a kith bot's name, mono: `kith · coder 1.4`. Opens a menu of where the package comes from
/// (changes, unpushed, pinned, version).
struct KithIdentityLine: View {
    let agent: String
    let store: KithInfoStore

    var body: some View {
        if store.info?.errors["package"] != nil {
            Text("Couldn't read the version.").font(.system(size: 11.5)).foregroundStyle(Palette.muted)
        } else if let package = store.info?.package, let chip = package.chip {
            DropdownMenu {
                var items: [MenuItem] = []
                if let remote = package.remote { items.append(MenuItem(remote, icon: "link") {}) }
                if package.dirty { items.append(MenuItem("Uncommitted changes", icon: "pencil") {}) }
                if package.unpushed { items.append(MenuItem("Not pushed", icon: "arrow.up") {}) }
                if let pinned = package.pinned { items.append(MenuItem("Pinned to \(pinned)", icon: "pin") {}) }
                items.append(MenuItem("Package version \(package.version ?? chip)", icon: "shippingbox") {})
                return items
            } label: {
                HStack(spacing: 4) {
                    Text("kith · \(agent) \(chip)")
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: 8, weight: .semibold))
                }
                .font(KithText.code.font)
                .foregroundStyle(Palette.muted)
                .padding(.horizontal, 9)
                .padding(.vertical, 3)
                .background(Palette.panel, in: Capsule())
            }
            .accessibilityLabel("Package \(agent) \(chip)")
        } else {
            Text("kith · \(agent)").font(KithText.code.font).foregroundStyle(Palette.muted)
        }
    }
}

/// The Details page for a kith bot, top to bottom (serve/docs/bot-info.md, app-style/agent-sheet.png): the host's
/// About rows, Schedules & routines (one list), Projects, Harness, then Skills, Tools and Plugins. Cost is the agent
/// page's "This month" glance, which opens Usage.
struct KithDetailsSections<About: View, Routines: View>: View {
    let store: KithInfoStore
    let about: About
    /// The routines list, given kith's routines and whether it couldn't read them.
    let routines: ([KithSchedule], Bool) -> Routines

    init(store: KithInfoStore, @ViewBuilder about: () -> About,
         @ViewBuilder routines: @escaping ([KithSchedule], Bool) -> Routines) {
        self.store = store
        self.about = about()
        self.routines = routines
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            switch store.phase {
            case .unavailable:
                about
                routines([], false)
            case .loading:
                about
                CardSection { SheetNote(text: "Loading kith details…") }
                routines([], false)
            case .loaded(let response):
                if let info = response.info {
                    if let failed = store.refreshError {
                        SheetNote(text: "Refresh failed: \(failed)", danger: true) { Task { await store.load(refresh: true) } }
                    }
                    sections(info)
                } else {
                    if let error = response.error {
                        SheetNote(text: "Kith details unavailable: \(error)", danger: true) { Task { await store.load(refresh: true) } }
                    }
                    about
                    routines([], false)
                }
            }
        }
    }

    @ViewBuilder private func sections(_ info: KithInfo) -> some View {
        about
        routines(info.schedules, info.errors["schedules"] != nil)
        KithMadeOf(info: info)
    }
}

/// The role prompt: a row that opens the full text in place.
struct KithInstructionsRow: View {
    let text: String
    @State private var open = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button {
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { open.toggle() }
            } label: {
                SheetRow(icon: "doc.text", title: "Instructions", detail: open ? nil : String(text.prefix(90)), open: open)
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? "Expanded" : "Collapsed")
            if open { MarkdownText(text).padding(.leading, 29) }
        }
    }
}

/// Advanced's "About" section: the package version as a row with the chip at the right. Tapping it lists where the
/// package comes from (changes, unpushed, pinned). A package with no version shows no row.
struct KithVersionSection: View {
    let store: KithInfoStore

    var body: some View {
        if store.info?.errors["package"] != nil {
            PageSection("About") { PageErrorLine("Couldn't read the version.") { Task { await store.load(refresh: true) } } }
        } else if let package = store.info?.package, let chip = package.chip {
            PageSection("About") {
                PageGrid {
                    DropdownMenu {
                        var items: [MenuItem] = []
                        if let remote = package.remote { items.append(MenuItem(remote, icon: "link") {}) }
                        if package.dirty { items.append(MenuItem("Uncommitted changes", icon: "pencil") {}) }
                        if package.unpushed { items.append(MenuItem("Not pushed", icon: "arrow.up") {}) }
                        if let pinned = package.pinned { items.append(MenuItem("Pinned to \(pinned)", icon: "pin") {}) }
                        items.append(MenuItem("Package version \(package.version ?? chip)", icon: "shippingbox") {})
                        return items
                    } label: {
                        SettingRow("Version", icon: "shippingbox") {
                            Text(chip).font(KithText.code.font).foregroundStyle(Palette.secondary)
                        }
                    }
                    .accessibilityLabel("Version \(chip)")
                }
            }
        }
    }
}
