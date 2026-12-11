import KithKit
import KithUI
import SwiftUI

/// The plan meters as page rows, one per limit of each account: the Usage page's Plans and One Mac's Plans both draw
/// them, so the title, the reset line and the service picture read the same on both.
struct PlanMeterRows: View {
    let meters: PlanMeters
    @AppStorage(SharedStore.usageIconStyleKey, store: UserDefaults(suiteName: SharedStore.appGroup))
    private var usageIconStyle = UsageIconStyle.character.rawValue

    var body: some View {
        PageGrid {
            // One flat list with ids that carry the account: two accounts of one provider share window ids.
            ForEach(rows) { row in
                PageMeterRow(title: row.title, value: row.value, fraction: row.fraction, detail: row.detail) {
                    ProviderMascot(row.provider, size: 40, style: UsageIconStyle(rawValue: usageIconStyle) ?? .character, alert: false)
                }
            }
        }
    }

    private struct Row: Identifiable {
        let id: String
        let title: String
        let value: String
        let fraction: Double
        let detail: String?
        let provider: UsageProvider
    }

    private var rows: [Row] {
        meters.accounts.flatMap { account -> [Row] in
            if account.provider.windows.isEmpty {
                return [Row(id: account.id, title: account.title, value: "No limit", fraction: 0, detail: nil, provider: account.provider)]
            }
            // Weekly above the session, as on the board.
            let windows = account.provider.windows.sorted { ($0.label == "Weekly" ? 0 : 1) < ($1.label == "Weekly" ? 0 : 1) }
            return windows.map { w in
                let pct = w.percent.rounded()
                return Row(id: "\(account.id)/\(w.id)", title: "\(account.title) · \(PlanMeters.shortWindowLabel(w.label))", value: "\(Int(pct))%",
                           fraction: pct / 100, detail: detail(pct, resetLine(w)), provider: account.provider)
            }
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

    /// Attention always comes with a word (DESIGN.md): from 90% the line says the plan is nearly used up.
    private func detail(_ percent: Double, _ reset: String?) -> String? {
        let line = [percent >= 90 ? "Almost used up" : nil, reset].compactMap { $0 }.joined(separator: " · ")
        return line.isEmpty ? nil : line.prefix(1).uppercased() + line.dropFirst()
    }
}
