import KithKit
import SwiftUI

/// Keys and accounts › a kith-auth service (GitHub, Stripe): who holds each of its keys, and the way to take one away.
/// The host has no delete for these, only a revoke per agent, so there is no end button.
struct KeyServicePage: View {
    let keys: KeysStore
    let service: String
    let back: String
    @State private var removing: KeyRemoval?

    private struct KeyRemoval: Identifiable {
        let key: KeyRecord
        let agent: String
        var id: String { key.profile + "/" + agent }
    }

    private var accounts: [KeyRecord] { keys.groups.first { $0.service == service }?.keys ?? [] }

    var body: some View {
        let accounts = accounts
        let name = KeysStore.serviceName(service)
        InnerPage(name, back: back, thing: true) {
            ServiceLogo(website: nil, site: KeysStore.serviceSite(service), name: name, size: 64)
        } context: {
            if accounts.count > 1 {
                PageStatus("\(accounts.count) accounts")
            } else if let key = accounts.first {
                PageStatus(lastUsed(key))
            }
        } content: {
            if accounts.isEmpty { PageEmptyLine("This key is gone.") }
            ForEach(accounts) { key in
                PageSection(accounts.count > 1 ? key.account : "Who has it", accessory: {
                    if accounts.count > 1 { Text(lastUsed(key)).font(.subheadline).foregroundStyle(Palette.secondary) }
                }) {
                    if key.agents.isEmpty { PageEmptyLine("No agent has it.") }
                    PageGrid {
                        ForEach(key.agents, id: \.self) { agent in
                            PageRow(title: keys.displayName(agent), subtitle: "",
                                    trailing: keys.removing.contains(key.profile + "/" + agent) ? .busy : .pill("Remove", action: { removing = KeyRemoval(key: key, agent: agent) })) {
                                KeyHolderFace(keys: keys, agent: agent)
                            }
                        }
                    }
                }
            }
            if let error = keys.error, !accounts.isEmpty { PageErrorLine(error) }
        }
        .kithDialog("Remove access?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                    message: removing.map { "\(keys.displayName($0.agent)) can no longer use the \($0.key.service) key \($0.key.account). The key stays on \(keys.store.hostName)." }) {
            guard let removal = removing else { return [] }
            return [DialogAction("Remove access", destructive: true) { Task { await keys.remove(agent: removal.agent, from: removal.key) } }]
        }
    }

    private func lastUsed(_ key: KeyRecord) -> String {
        guard let date = key.lastUsedDate else { return "Never used" }
        return "Last used " + RelativeTime.day(date)
    }
}
