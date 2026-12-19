import KithKit
import SwiftUI

/// A model account's tile: the provider's bundled mark (Claude on coral, ChatGPT on ink), the letter when the harness
/// has no mark.
struct ModelTile: View {
    let harness: String
    let name: String
    var size: CGFloat = 46
    @Environment(\.colorScheme) private var scheme

    init(account: HarnessAccount, size: CGFloat = 46) {
        self.init(harness: account.harness, name: KeysAndAccountsView.modelName(account), size: size)
    }

    init(harness: String, name: String, size: CGFloat = 46) {
        self.harness = harness
        self.name = name
        self.size = size
    }

    /// The bundled AgentIcons registry id for a harness; other harnesses use their own id.
    static func registry(_ harness: String) -> String {
        switch harness {
        case "claude": "claude-acp"
        case "codex": "codex-acp"
        default: harness
        }
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
        let dark = scheme == .dark
        let registry = Self.registry(harness)
        Group {
            if AgentIcon.hasMark(registry) {
                Image("agent-\(registry)", bundle: .module).renderingMode(.template).resizable().scaledToFit()
                    .frame(width: size * 0.56, height: size * 0.56)
                    .foregroundStyle(markColor(dark: dark))
            } else {
                Text(harness == "codex" ? "X" : name.prefix(1).uppercased())
                    .font(.system(size: size * 0.39, weight: .semibold, design: .rounded))
                    .foregroundStyle(markColor(dark: dark))
            }
        }
        .frame(width: size, height: size)
        .background(fill(dark: dark), in: shape)
        .overlay {
            if harness == "codex", dark { shape.inset(by: 0.5).stroke(Color.white.opacity(0.12), lineWidth: 1) }
        }
    }

    private func markColor(dark: Bool) -> Color {
        switch harness {
        case "claude": dark ? Color(hex: 0xF2A27D) : Color(hex: 0xC4552D)
        case "codex": .white
        default: Palette.text
        }
    }

    private func fill(dark: Bool) -> AnyShapeStyle {
        switch harness {
        case "claude": AnyShapeStyle(dark ? Color(hex: 0x3A2A22) : Color(hex: 0xC4552D).opacity(0.16))
        case "codex": AnyShapeStyle(dark ? Color.black : Color(hex: 0x1F1F23))
        default: AnyShapeStyle(Palette.bubbleAgent)
        }
    }
}

/// Keys and accounts › a model account (Claude, ChatGPT): how full it is, and what happens when it is. The host sends no
/// plan name ("Max") and no per-account agent list, so the state line says how it stands and the page has no Who has it.
struct ModelAccountPage: View {
    let keys: KeysStore
    let id: String
    let back: String
    @Environment(\.dismiss) private var pop

    private var account: HarnessAccount? { keys.modelAccounts?.first { $0.id == id } }

    var body: some View {
        if let account {
            page(account)
        } else {
            InnerPage("Account", back: back, thing: true) {
                TileIcon(systemName: "person.crop.circle", size: 64)
            } context: {
                EmptyView()
            } content: {
                PageEmptyLine("This account is gone.")
            }
        }
    }

    private func page(_ a: HarnessAccount) -> some View {
        let provider = a.harness == "codex" ? "ChatGPT" : a.harness == "claude" ? "Claude" : a.harness.capitalized
        let other = a.harness == "codex" ? "Claude" : "ChatGPT"
        let working = keys.busy.contains("model:" + a.id)
        var shell = InnerPage(KeysAndAccountsView.modelName(a), back: back, thing: true) {
            ModelTile(account: a, size: 64)
        } context: {
            PageStatus(stateLine(a), dot: dot(a))
        } content: {
            let meters = Self.meters(a)
            if !meters.isEmpty {
                PageSection("Used") {
                    PageGrid {
                        ForEach(meters, id: \.title) { meter in
                            PageMeterRow(title: meter.title, value: "\(Int(meter.percent.rounded()))%", fraction: meter.percent / 100, detail: meter.detail) {
                                TileIcon(systemName: meter.icon)
                            }
                        }
                    }
                }
            }
            if let cross = keys.crossHarness {
                let choosing = keys.busy.contains("cross-harness")
                PageSection("When it's full") {
                    PageGrid {
                        PageRow(title: "Wait until it resets", subtitle: "", trailing: choosing ? .busy : cross ? PageRowTrailing.none : .done(label: "Chosen"),
                                open: { Task { await keys.setCrossHarness(false) } }) {
                            TileIcon(systemName: "clock")
                        }
                        PageRow(title: "Use \(other) instead", subtitle: "", trailing: choosing ? .busy : cross ? .done(label: "Chosen") : PageRowTrailing.none,
                                open: { Task { await keys.setCrossHarness(true) } }) {
                            ModelTile(harness: a.harness == "codex" ? "claude" : "codex", name: other)
                        }
                    }
                }
            }
            if let error = keys.changeError { PageErrorLine(error) }
            if a.status != .signedOut {
                PageEndButton("Sign out of \(provider)", role: .destructive,
                              confirm: (title: "Sign out of \(provider)?",
                                        message: "Agents stop using this account. Sign in again on \(keys.store.hostName) to bring it back.",
                                        action: "Sign out")) {
                    Task { if await keys.signOut(model: a.id) { pop() } }
                }
                .disabled(working || keys.store.isOffline)
            }
        }
        if a.status == .signedOut {
            shell = shell.alert {
                PageAlert(title: "Signed out", detail: "Agents can't use it until it is signed in again on \(keys.store.hostName).")
            }
        }
        return shell
    }

    private func stateLine(_ a: HarnessAccount) -> String {
        switch a.status {
        case .ready: return "Ready"
        case .signedOut: return "Signed out"
        default: return String(a.state().prefix(1)).uppercased() + a.state().dropFirst()
        }
    }

    private func dot(_ a: HarnessAccount) -> PageStatusDot {
        switch a.status {
        case .ready: .ok
        case .out, .signedOut: .attention
        default: .off
        }
    }

    struct Meter {
        let title: String
        let percent: Double
        let detail: String?
        let icon: String
    }

    /// The week first, then the session, then any other window the host names.
    static func meters(_ a: HarnessAccount, now: Date = .now) -> [Meter] {
        a.windows
            .sorted { rank($0.name) < rank($1.name) }
            .compactMap { window in
                guard let percent = window.percent else { return nil }
                let title: String
                let icon: String
                switch window.name {
                case "seven_day": (title, icon) = ("This week", "clock")
                case "five_hour": (title, icon) = ("This session", "timer")
                default: (title, icon) = (PlanMeters.windowLabel(window.name), "gauge")
                }
                return Meter(title: title, percent: percent, detail: window.resetsAt.flatMap { resets($0, now: now) }, icon: icon)
            }
    }

    private static func rank(_ name: String) -> Int {
        switch name {
        case "seven_day": 0
        case "five_hour": 1
        default: 2
        }
    }

    /// "Resets at 15:00" today, "Resets Thursday" within the week, else the date. Nothing for a time already past.
    static func resets(_ date: Date, now: Date = .now) -> String? {
        guard date > now else { return nil }
        if Calendar.current.isDate(date, inSameDayAs: now) { return "Resets at " + date.formatted(date: .omitted, time: .shortened) }
        if date.timeIntervalSince(now) < 6 * 86_400 { return "Resets " + date.formatted(.dateTime.weekday(.wide)) }
        return "Resets " + date.formatted(.dateTime.day().month(.abbreviated))
    }
}
