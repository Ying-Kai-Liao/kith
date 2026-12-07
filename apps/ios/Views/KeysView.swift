import KithKit
import KithUI
import SwiftUI

/// Settings › Keys and accounts, the owner's only: the service and connector keys on this computer with who holds each
/// (`KeysAndAccountsView`). The screen never shows or asks for a value.
struct KeysSection: View {
    let store: BotStore
    @State private var keys: KeysStore
    @State private var showing = false

    init(store: BotStore) {
        self.store = store
        _keys = State(initialValue: KeysStore(store: store))
        _showing = State(initialValue: DemoScreens.name == "keys-list") // the screenshot demo opens the list
    }

    var body: some View {
        CardSection("Keys and accounts", footer: "Service keys your agents use, kept in the Keychain on \(store.hostName). Agents never see them.") { // pronoun-ok: about bots, agents or things
            Button { showing = true } label: {
                LinkRow { Label("Keys and accounts", systemImage: "key") }
            }
            .buttonStyle(.plain)
        }
        .kithSheet(isPresented: $showing) { KeysAndAccountsView(keys: keys, hostName: store.hostName) }
    }
}
