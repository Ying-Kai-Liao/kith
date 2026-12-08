import KithKit
import SwiftUI

/// Password managers › Keychain: the keys Kith keeps on the computer, by name only. A key's value is never here;
/// opening a row goes to the page where it can be replaced or deleted.
struct KeychainDetail: View {
    let keys: KeysStore
    let hostName: String
    let go: (KeysRoute?) -> Void
    let back: () -> Void

    var body: some View {
        let entries = keys.keychainEntries
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton(action: back).keyboardShortcut(.cancelAction)
            } title: {
                Text("").font(.body.weight(.semibold))
            } trailing: {
                EmptyView()
            }
            PageScroll {
                IdentityHeader(name: "Keychain") {
                    TileIcon(systemName: "key").frame(width: 64, height: 64)
                } context: {
                    PageContextLine("On \(hostName)")
                }
                PageSection("Keys", accessory: { if !entries.isEmpty { PageSectionCount(text: "\(entries.count)") } }) {
                    if entries.isEmpty {
                        PageEmptyLine("No keys yet.")
                        PageEmptyLine("An agent asks you when it needs one.")
                    } else {
                        PageGrid {
                            ForEach(entries) { entry in
                                PageRow(title: entry.title, subtitle: entry.subtitle, trailing: .chevron, open: { go(entry.route) }) {
                                    logo(for: entry.route)
                                }
                            }
                        }
                    }
                }
                PageEmptyLine("Kith never shows a key's value. Open a key to replace or delete it.")
            }
        }
        .background(Palette.background)
    }

    /// The same logo the Services row of that key shows.
    @ViewBuilder private func logo(for route: KeysRoute) -> some View {
        switch route {
        case .connector(let id):
            if let c = keys.connector(id) {
                if c.kind == "composio" {
                    AppLogo(url: c.logo, name: c.name, size: 46)
                } else {
                    ServiceLogo(website: nil, name: c.name, registryName: c.registryName, size: 46)
                }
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
