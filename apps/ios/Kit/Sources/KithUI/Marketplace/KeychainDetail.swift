import KithKit
import SwiftUI

/// Password managers › Keychain: the keys Kith keeps on the computer, by name only. A key's value is never here;
/// opening a row goes to the page where it can be replaced or deleted (pushed, so Back names Keychain).
struct KeychainDetail: View {
    let keys: KeysStore
    let hostName: String
    let back: String
    @State private var opened: KeysRoute?

    var body: some View {
        let entries = keys.keychainEntries
        InnerPage("Keychain", back: back, thing: true) {
            TileIcon(systemName: "key", size: 64)
        } context: {
            PageContextLine(entries.isEmpty ? "No keys" : "\(entries.count) \(entries.count == 1 ? "key" : "keys")")
        } content: {
            PageSection("Keys", accessory: { if !entries.isEmpty { PageSectionCount(text: "\(entries.count)") } }) {
                if entries.isEmpty {
                    PageEmptyLine("No keys yet.", hint: "An agent asks you when it needs one.")
                } else {
                    PageGrid {
                        ForEach(entries) { entry in
                            PageRow(title: entry.title, subtitle: entry.subtitle, trailing: .chevron, open: { opened = entry.route }) {
                                logo(for: entry.route)
                            }
                        }
                    }
                }
            }
        }
        .navigationDestination(item: $opened) { route in
            KeysDestination(route: route, keys: keys, hostName: hostName, back: "Keychain", root: false)
        }
    }

    /// The same logo the Services row of that key shows.
    @ViewBuilder private func logo(for route: KeysRoute) -> some View {
        switch route {
        case .connector(let id):
            if let c = keys.connector(id) {
                KeyConnectorLogo(connector: c)
            } else {
                TileIcon(systemName: "key")
            }
        case .service(let service):
            ServiceLogo(website: nil, site: KeysStore.serviceSite(service), name: KeysStore.serviceName(service))
        default:
            TileIcon(systemName: "key")
        }
    }
}
