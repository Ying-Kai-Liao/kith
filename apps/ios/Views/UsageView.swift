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
                PlanMeterRows(meters: meters)
            }
        }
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
