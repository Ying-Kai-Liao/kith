import KithKit
import SwiftUI

/// "Give it a key" on the agent's Keys page: the owner's saved keys this agent doesn't hold, grouped by service like
/// You › Keys, and "Add a new key" last. Picking a key grants it and closes; adding opens a Key card in the agent's
/// chat, so the secret is typed there and never in this sheet.
struct GiveKeySheet: View {
    let store: AccessStore
    @Environment(BotStore.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var adding: Bool
    @State private var service = ""
    @State private var account = ""

    init(store: AccessStore, adding: Bool = false) {
        self.store = store
        _adding = State(initialValue: adding)
    }

    private var canOpen: Bool {
        SecretRules.validAccount(service) && SecretRules.validAccount(account) && !store.removing.contains("give/new")
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    if adding { newKey } else { picker }
                    if let error = store.giveError {
                        Text("Not given: \(error)").font(.footnote).foregroundStyle(Palette.danger)
                    }
                }
                .padding(16)
            }
            .background(Palette.background)
            .navigationTitle(adding ? "Add a new key" : "Give \(store.agent) a key")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(adding ? "Back" : "Cancel") { if adding { adding = false } else { dismiss() } }
                }
            }
        }
        .tint(Palette.text)
    }

    @ViewBuilder private var picker: some View {
        switch store.keys {
        case .hidden: SheetNote(text: "This computer doesn't list keys for you.")
        case .loading: CardSection { SheetNote(text: "Loading…") }
        case .failed(let message): CardSection { SheetNote(text: "Couldn't read the keys: \(message)", danger: true) }
        case .loaded:
            ForEach(KeyRecord.grouped(store.giveable), id: \.service) { group in
                CardSection(KeysStore.serviceName(group.service)) {
                    ForEach(group.keys) { key in
                        Button { Task { if await store.give(key) { dismiss() } } } label: {
                            SheetRow(icon: "key", title: key.account, detail: AccessTab.keyDetail(key) { kithAgo($0, now: $1) }) {
                                if store.removing.contains("give/" + key.profile) {
                                    ProgressView().controlSize(.small)
                                } else {
                                    Text("Give").font(.system(size: 12.5)).foregroundStyle(Palette.muted)
                                }
                            }
                        }
                        .buttonStyle(.plain)
                        .disabled(model.isOffline || !store.removing.isEmpty)
                    }
                }
            }
            CardSection {
                Button { store.clearGiveError(); adding = true } label: {
                    SheetRow(icon: "plus", title: "Add a new key", chevron: true)
                }
                .buttonStyle(.plain)
                .disabled(model.isOffline)
            }
        }
    }

    /// Names only: the service and account label. The key itself is typed into the card this opens in the agent's chat.
    @ViewBuilder private var newKey: some View {
        CardSection(footer: "A card opens in \(store.agent)'s chat. Paste the key there; it goes to this computer's Keychain.") {
            TextField("Service, like github", text: $service)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
            TextField("Account, like work", text: $account)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
        }
        Button {
            Task { if await store.openKeyCard(service: service, account: account) { dismiss() } }
        } label: {
            Text("Open the key card").frame(maxWidth: .infinity)
        }
        .buttonStyle(.primary)
        .disabled(!canOpen || model.isOffline)
    }
}
