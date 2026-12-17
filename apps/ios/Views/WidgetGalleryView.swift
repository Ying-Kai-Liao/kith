import ActivityKit
import KithKit
import KithUI
import SwiftUI
import WidgetKit

/// The State tab's Widget page. The installed widgets and these previews share their rendering components.
struct WidgetGalleryView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var page: Page?
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var kind = "bots"
    @State private var providerID = "claude"
    @State private var size = "medium"
    /// The names of the Kith widgets on the Home or Lock Screen; nil until checked.
    @State private var installed: [String]?
    @State private var widgetCheckFailed = false
    @AppStorage("liveActivitiesEnabled") private var liveActivities = true
    @State private var liveActivitiesAllowed = ActivityAuthorizationInfo().areActivitiesEnabled
    @AppStorage(SharedStore.usageIconStyleKey, store: UserDefaults(suiteName: SharedStore.appGroup))
    private var usageIconStyle = UsageIconStyle.character.rawValue

    /// Sample data where there is some, else what the computer last reported.
    private var provider: UsageProvider? {
        (Usage.widgetPreview.providers + SharedStore.activeContext.usage.values.flatMap(\.providers)).first { $0.id == providerID }
    }
    private var providers: [(id: String, label: String)] {
        let reported = SharedStore.activeContext.usageProviders
        var names = Dictionary(uniqueKeysWithValues: reported.map { ($0.id, $0.name) })
        // Keep both built-in providers selectable even when the shared snapshot is empty/stale.
        for provider in Usage.widgetPreview.providers where names[provider.id] == nil {
            names[provider.id] = provider.name
        }
        return names.map { (id: $0.key, label: $0.value) }.sorted { $0.label < $1.label }
    }

    private static let looks: [(id: String, title: String, detail: String, symbol: String)] = [
        ("bots", "Bots", "who needs you, what's running", "bubble.left.and.bubble.right"),
        ("team", "Team", "four bots you pick", "person.2"),
        ("limits", "Usage limits", "highest limit, every provider", "chart.bar"),
        ("provider", "Provider usage", "Claude Code, Codex, or any provider", "gauge.with.dots.needle.33percent"),
    ]

    /// Team is one size; the limits widget has two.
    private var sizes: [(id: String, label: String)] {
        let all = [("small", "Small"), ("medium", "Medium"), ("large", "Large")]
        return kind == "limits" ? Array(all.prefix(2)) : all
    }
    private var shownSize: String { kind == "team" ? "small" : kind == "limits" && size == "large" ? "medium" : size }

    var body: some View {
        let base = InnerPage("Widgets", back: "You") {
            TileIcon(systemName: "square.grid.2x2").frame(width: 36, height: 36)
        } context: {
            PageContextLine("This iPhone")
        } content: {
            preview
            PageSection("Look") {
                PageGrid {
                    SettingMenuRow("Widget", icon: "square.grid.2x2", selection: $kind, options: Self.looks.map { ($0.id, $0.title) })
                    if kind != "team" {
                        SettingMenuRow("Size", icon: "arrow.up.left.and.arrow.down.right",
                                       selection: Binding(get: { shownSize }, set: { size = $0 }),
                                       options: sizes.map { ($0.id, $0.label) })
                    }
                    if kind == "provider" {
                        SettingMenuRow("Provider", icon: "gauge.with.dots.needle.33percent", selection: $providerID,
                                       options: providers.map { ($0.id, $0.label) })
                    }
                    SettingMenuRow("Usage icon", icon: "person.crop.square", selection: $usageIconStyle,
                                   options: [(UsageIconStyle.character.rawValue, "Character"), (UsageIconStyle.original.rawValue, "Original icon")])
                }
            }
            PageSection("On this iPhone") {
                PageGrid {
                    SettingRow("Added", subtitle: checkDetail, icon: installed?.isEmpty == false ? "checkmark" : "square.grid.2x2") {
                        if widgetCheckFailed { PagePill(title: "Check again") { checkWidgets() } }
                    }
                    PageRow(title: "Lock Screen widgets", subtitle: "", trailing: .chevron,
                            open: { page = .lockScreen }) { TileIcon(systemName: "lock.rectangle") }
                }
                PageFooter("Touch and hold the Home Screen to add one.")
            }
            // No section title: the first row already says Live Activities.
            PageGrid {
                SettingToggleRow("Live Activities", subtitle: "Running agents, live", icon: "dot.radiowaves.left.and.right",
                                 isOn: $liveActivities)
                PageRow(title: "Lock Screen", subtitle: "", trailing: .chevron, open: { page = .liveActivity }) {
                    TileIcon(systemName: "rectangle.on.rectangle")
                }
                PageRow(title: "Dynamic Island", subtitle: "", trailing: .chevron, open: { page = .island }) {
                    TileIcon(systemName: "capsule")
                }
            }
            .id(Self.endID)
        }
        // The alert only exists while iOS has Live Activities off, so an empty slot adds no gap.
        let shown = liveActivitiesAllowed ? base : base.alert {
            PageAlert(title: "Live Activities are off in Settings", detail: "Agents can't show progress on the Lock Screen until Live Activities are on.",
                      action: .init("Open Settings") { UIApplication.shared.open(URL(string: UIApplication.openSettingsURLString)!) })
        }
        return ScrollViewReader { proxy in
            shown
        .defaultScrollAnchor(scrolledShot ? UnitPoint.bottom : UnitPoint.top)
        // The `widgets-scrolled` shot scrolls to the foot of the page once it has settled: a bottom anchor
        // alone stops short while the preview and the widget check are still sizing the content.
        .task {
            guard scrolledShot else { return }
            try? await Task.sleep(for: .milliseconds(500))
            proxy.scrollTo(Self.endID, anchor: .bottom)
        }
        .navigationDestination(item: $page) { page in
            switch page {
            case .lockScreen: LockWidgetGalleryView()
            case .liveActivity: ActivityGalleryPage(forms: [.lockScreen])
            case .island: ActivityGalleryPage(forms: [.compact, .minimal, .expanded])
            }
        }
        .task { checkWidgets() }
        .onChange(of: kind) { _, _ in if !sizes.contains(where: { $0.id == size }) { size = "small" } }
        .onChange(of: usageIconStyle) { _, _ in WidgetCenter.shared.reloadTimelines(ofKind: "KithProviderUsage") }
        .onChange(of: liveActivities) { _, value in if !value { LiveActivities.shared.endAll() } }
        .onChange(of: scenePhase) { _, phase in
            guard phase == .active else { return }
            liveActivitiesAllowed = ActivityAuthorizationInfo().areActivitiesEnabled
            checkWidgets()
        }
        }
    }

    private static let endID = "widgets-end"

    private enum Page: Hashable { case lockScreen, liveActivity, island }

    private var scrolledShot: Bool {
        #if DEBUG
        DemoScreens.name == "widgets-scrolled"
        #else
        false
        #endif
    }

    private var checkDetail: String {
        if widgetCheckFailed { return "Couldn't check" }
        guard let installed else { return "…" }
        return installed.isEmpty ? "None yet" : "\(installed.count) added · \(installed.joined(separator: ", "))"
    }

    /// The widget on a soft wallpaper, as it would sit on the Home Screen.
    private var preview: some View {
        PreviewSky {
            // The pill sits under the widget, not on its rounded corner.
            VStack(spacing: 8) {
                widget
                Text("Sample data")
                    .font(.system(size: 10.5, weight: .semibold)).foregroundStyle(Palette.muted)
                    .padding(.horizontal, 8).padding(.vertical, 4)
                    .background(WidgetStyle.ground.opacity(0.85), in: Capsule())
            }
            .padding(18)
            .frame(maxWidth: .infinity)
        }
    }

    @ViewBuilder private var widget: some View {
        let small = shownSize == "small"
        Group {
            switch kind {
            case "provider":
                if let provider {
                    ProviderWidgetCard(provider: provider, layout: shownSize == "large" ? .large : small ? .small : .medium,
                                       computer: "Mac mini")
                }
            case "limits":
                UsageLimitsCard(usage: .widgetPreview, medium: !small, computer: "Mac mini")
            case "team":
                BotsTeamCard(bots: Bot.widgetPreview)
            default:
                BotsWidgetCard(bots: Bot.widgetPreview, wide: !small, large: shownSize == "large")
            }
        }
        .padding(14)
        .frame(width: small ? 158 : nil, height: shownSize == "large" ? 338 : 158)
        .frame(maxWidth: small ? 158 : .infinity)
        .background(WidgetStyle.ground, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
        .shadow(color: .black.opacity(0.08), radius: 8, y: 3)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(shownSize.capitalized) widget preview")
    }

    private func checkWidgets() {
        let animation = Motion.reduced(Motion.layout, reduceMotion)
        withAnimation(animation) { widgetCheckFailed = false }
        WidgetCenter.shared.getCurrentConfigurations { result in
            let kinds = (try? result.get())?.map(\.kind).filter { $0.hasPrefix("Kith") }
            Task { @MainActor in
                withAnimation(animation) {
                    installed = kinds.map { Self.names(of: $0) }
                    widgetCheckFailed = kinds == nil
                }
            }
        }
    }

    /// Distinct widget names, in the order the gallery lists them.
    private static func names(of kinds: [String]) -> [String] {
        let names = ["KithBots": "Bots", "KithTeam": "Team", "KithUsage": "Usage limits",
                     "KithProviderUsage": "Provider usage", "KithClaudeUsage": "Provider usage", "KithCodexUsage": "Provider usage"]
        var seen: [String] = []
        for kind in kinds.sorted() { if let name = names[kind], !seen.contains(name) { seen.append(name) } }
        return seen
    }
}

/// A Live Activity or Dynamic Island preview, pushed from Widgets.
private struct ActivityGalleryPage: View {
    let forms: [BotActivityPreview.Form]
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton(label: "Widgets") { dismiss() }
            } title: {
                EmptyView()
            } trailing: {
                EmptyView()
            }
            ActivityGalleryView(forms: forms)
        }
        .background(Palette.background)
        .hidesSystemNavigationBar()
    }
}
