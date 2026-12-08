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
                Text("Kith keeps keys on \(hostName), encrypted with a key held in its Keychain. Agents use the keys without ever seeing the values.")
                    .font(.subheadline).foregroundStyle(Palette.secondary)
                PageSection("Keys", accessory: { if !entries.isEmpty { PageSectionCount(text: "\(entries.count)") } }) {
                    if entries.isEmpty {
                        PageEmptyLine("No keys yet.")
                        PageEmptyLine("An agent asks you when it needs one.")
                    } else {
                        PageGrid {
                            ForEach(entries) { entry in
                                PageRow(title: entry.title, subtitle: entry.subtitle, trailing: .chevron, open: { go(entry.route) }) {
                                    TileIcon(systemName: "key")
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
}
