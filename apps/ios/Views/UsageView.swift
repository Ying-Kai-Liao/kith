import KithKit
import KithUI
import SwiftUI

/// Usage (You > Usage): the month's cost at API prices as the big number, then plan meters, a row per limit of each
/// account, and, for the computer's owner, a meter row per agent.
struct UsageView: View {
    @Environment(BotStore.self) private var model
    /// The owned computers worth switching between, and what picking one does; none keeps the Mac's name as a plain line.
    var computers: [Computer] = []
    var pick: (ComputerID) -> Void = { _ in }
    /// Each account's windows (host fact 0.1); nil until the host answers, or when it can't (older host, not the owner).
    @State private var harness: [HarnessAccount]?
    /// The first read of the accounts has ended, however it ended.
    @State private var plansSettled = false
    @State private var spend: SpendModel?
    @State private var reload = 0
    @AppStorage(SharedStore.usageIconStyleKey, store: UserDefaults(suiteName: SharedStore.appGroup))
    private var usageIconStyle = UsageIconStyle.character.rawValue
    private var meters: PlanMeters { PlanMeters(model.usage, accounts: harness) }

    var body: some View {
        InnerPage("Usage", back: "You") {
            TileIcon(systemName: "chart.bar", size: 36)
        } context: {
            ComputerContextMenu(hostName: model.computer.name, computers: computers, pick: pick)
        } content: {
            if let spend { totalBlock(spend) }
            plans
            if let spend, let report = spend.report, !spend.unsupported, model.isOwner {
                SpendByAgent(store: model, report: report) { reload += 1 }
            }
        }
        .task(id: "\(model.computer.id)/\(reload)") {
            let fresh = SpendModel(store: model)
            spend = fresh
            await loadAccounts()
            await fresh.load()
        }
        .refreshable {
            await model.refreshUsage()
            await loadAccounts()
            await spend?.load()
        }
    }

    @ViewBuilder private func totalBlock(_ spend: SpendModel) -> some View {
        if model.isOwner, !spend.unsupported {
            if let report = spend.report {
                SpendTotal(report: report)
            } else if let error = spend.error {
                PageErrorState(error) { reload += 1 }
            }
        }
    }

    private var plans: some View {
        PageSection("Plans") {
            if meters.accounts.isEmpty {
                if plansSettled {
                    PageEmptyLine(model.isOwner ? "No plan limits yet." : "No usage information yet.")
                } else {
                    PageSkeleton(rows: 2)
                }
            } else {
                PageGrid {
                    // One flat list with ids that carry the account: two accounts of one provider share window ids.
                    ForEach(planRows) { row in
                        PageMeterRow(title: row.title, value: row.value, fraction: row.fraction, detail: row.detail) {
                            mascot(row.provider)
                        }
                    }
                }
            }
        }
    }

    private struct PlanRow: Identifiable {
        let id: String
        let title: String
        let value: String
        let fraction: Double
        let detail: String?
        let provider: UsageProvider
    }

    private var planRows: [PlanRow] {
        meters.accounts.flatMap { account -> [PlanRow] in
            if account.provider.windows.isEmpty {
                return [PlanRow(id: account.id, title: account.title, value: "No limit", fraction: 0, detail: nil, provider: account.provider)]
            }
            // Weekly above the session, as on the board.
            let windows = account.provider.windows.sorted { ($0.label == "Weekly" ? 0 : 1) < ($1.label == "Weekly" ? 0 : 1) }
            return windows.map { w in
                let pct = w.percent.rounded()
                return PlanRow(id: "\(account.id)/\(w.id)", title: "\(account.title) · \(windowName(w.label))", value: "\(Int(pct))%",
                               fraction: pct / 100, detail: detail(pct, resetLine(w)), provider: account.provider)
            }
        }
    }

    /// Short window names: "Claude · school · this session" truncated beside 91%.
    private func windowName(_ label: String) -> String {
        switch label {
        case "Weekly": "week"
        case "5-hour": "session"
        default: label
        }
    }

    /// "Resets Thursday at 10:00", or "Resets at 15:00" when it is today: day spelled out, 24-hour time.
    private func resetLine(_ w: UsageWindow) -> String? {
        guard let d = w.resetDate else { return w.resetsShort() }
        guard d > .now else { return nil }
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = Calendar.current.isDateInToday(d) ? "'at' HH:mm" : "EEEE 'at' HH:mm"
        return "resets " + f.string(from: d)
    }

    private func mascot(_ provider: UsageProvider) -> some View {
        ProviderMascot(provider, size: 40, style: UsageIconStyle(rawValue: usageIconStyle) ?? .character, alert: false)
    }

    /// Attention always comes with a word (DESIGN.md): from 90% the line says the plan is nearly used up.
    private func detail(_ percent: Double, _ reset: String?) -> String? {
        let line = [percent >= 90 ? "Almost used up" : nil, reset].compactMap { $0 }.joined(separator: " · ")
        return line.isEmpty ? nil : line.prefix(1).uppercased() + line.dropFirst()
    }
}

extension UsageView {
    /// An answer that fails keeps what is shown: the provider sets stand in until the host reads the accounts.
    private func loadAccounts() async {
        defer { plansSettled = true }
        if let demo = DemoScreens.meterAccounts { harness = demo; return }
        guard model.isOwner, let client = model.client else { return }
        if let answer = try? await client.accounts() { harness = answer.accounts }
    }
}
