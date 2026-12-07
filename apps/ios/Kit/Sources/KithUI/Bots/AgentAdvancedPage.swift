import KithKit
import SwiftUI

/// What the agent page used to show on its own page and Advanced now holds: how it is limited and what it is told.
struct AgentAdvancedRules {
    let asksBefore: String
    let limit: String
    let limitEnabled: Bool
    /// kith's role prompt, which opens in place; nil gets the standing instructions editor.
    let rolePrompt: String?
    let editInstructions: () -> Void
    let editLimit: () -> Void
    let makeTemplate: () -> Void
}

/// The agent page's Advanced page (mock agadv:): how it thinks, where it works, accounts and keys, routines, and what it
/// is made of. Model, effort, engine and call model are written through to kith and show kith's answer, not the pick.
/// Skills and tools are view only: changes go through builder.
struct AgentAdvancedPage: View {
    let name: String
    @Binding var draft: BotDraft
    let kith: KithInfoStore?
    let access: AccessStore?
    let shown: BotSections
    let open: (AgentSubpage) -> Void
    /// Puts a draft in builder's chat; nil when this computer has no builder.
    let askBuilder: ((String) -> Void)?
    /// Puts a draft in this agent's own chat; nothing is sent.
    let askAgent: (String) -> Void
    let rules: AgentAdvancedRules
    @Environment(BotStore.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            limits
            CardSection(footer: "Say it in your words. \(name) shows the change and waits for your Allow.") {
                Button { askAgent("I want to change how you work: ") } label: {
                    SheetRow(icon: "sparkles", title: "Ask \(name) to change these", chevron: true)
                }
                .buttonStyle(.plain)
            }
            if let kith {
                CardSection("How it thinks", footer: model.isOffline ? "\(model.hostName) is offline, so these can't change now." : nil) {
                    HqSettingsRows(store: kith, showsPermission: false, showsCallModel: false)
                }
                .disabled(model.isOffline)
            } else {
                SheetNote(text: "Engine, model and effort come from Kith on the computer.")
            }
            BotSettingsForm(draft: $draft, error: nil, scrolls: false, part: .workspace, shown: shown, kith: kith)
            CardSection("Accounts and keys") {
                Button { open(.keys) } label: {
                    SheetRow(icon: "key", title: "Keys", value: keysValue, chevron: true)
                }
                .buttonStyle(.plain)
                .disabled(access?.available == false)
            }
            CardSection("Activity") {
                SwitchRow("Show summary on row", detail: "The list shows the latest thread's summary instead of the last message, once one is written.",
                          isOn: Binding(get: { draft.rowShowsSummary ?? false }, set: { draft.rowShowsSummary = $0 }))
            }
            if let info = kith?.info {
                KithMadeOf(info: info, showsEngine: false)
                CardSection(footer: "Skills and tools change through builder. It shows the change and waits for your Allow.") {
                    Button { askBuilder?("I want to change \(name)'s skills or tools: ") } label: {
                        SheetRow(icon: "sparkles", title: "Ask builder", detail: askBuilder == nil ? "builder isn't on this computer" : nil,
                                 chevron: true)
                    }
                    .buttonStyle(.plain)
                    .disabled(askBuilder == nil)
                }
                if let agent = model.bots[draft.id ?? ""]?.hqAgent, let kith {
                    HStack { KithIdentityLine(agent: agent, store: kith); Spacer(minLength: 0) }
                }
            }
        }
    }

    /// Instructions, asks before and limit, the switches, and the template: all of it reachable from here.
    @ViewBuilder private var limits: some View {
        CardSection {
            if let prompt = rules.rolePrompt {
                KithInstructionsRow(text: prompt)
            } else {
                Button(action: rules.editInstructions) {
                    SheetRow(icon: "doc.text", title: "Instructions",
                             detail: draft.description.isEmpty ? "Rules that always apply" : String(draft.description.prefix(90)), chevron: true)
                }
                .buttonStyle(.plain)
            }
            Button { open(.permissions) } label: {
                SheetRow(icon: "checkmark.shield", title: "Asks before", value: rules.asksBefore, chevron: true)
            }
            .buttonStyle(.plain)
            .disabled(access?.available == false)
            Button(action: rules.editLimit) {
                SheetRow(icon: "gauge.with.dots.needle.33percent", title: "Limit", value: rules.limit, chevron: true)
            }
            .buttonStyle(.plain)
            .disabled(!rules.limitEnabled)
        }
        CardSection {
            SwitchRow("Notifications", detail: "When it needs you or finishes",
                      isOn: Binding(get: { draft.notify ?? true }, set: { draft.notify = $0 }))
            if model.screen != nil {
                SwitchRow("Use the computer", detail: model.screen?.controlReady != true
                              ? "Set up Computer access in Kith on that computer first."
                              : "Let it see the screen and use the mouse and keyboard.",
                          isOn: Binding(get: { draft.computer ?? false }, set: { draft.computer = $0 }))
            }
        }
        CardSection {
            Button(action: rules.makeTemplate) {
                SheetRow(icon: "square.on.square", title: "Create template", chevron: true)
            }
            .buttonStyle(.plain)
        }
    }

    private var keysValue: String {
        guard let access else { return "" }
        if case .loaded = access.keys { return access.held.isEmpty ? "None" : "\(access.held.count)" }
        return ""
    }
}

/// The agent's Keys page (mock agkeys:): only the keys this agent holds, with Remove, and "Give it a key" at the end
/// (owner only). The global Keys page is unchanged.
struct AgentKeysPage: View {
    let store: AccessStore
    @Environment(BotStore.self) private var model
    @State private var giving = false

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            switch store.keys {
            case .hidden: SheetNote(text: "This computer doesn't list keys for you.")
            case .loading: CardSection { SheetNote(text: "Loading…") }
            case .failed(let message): CardSection { SheetNote(text: "Couldn't read the keys: \(message)", danger: true) }
            case .loaded:
                if store.held.isEmpty {
                    CardSection(footer: "When it needs one, it asks you in its chat.") { SheetNote(text: "No keys yet") }
                } else {
                    CardSection(footer: "Remove takes this agent off the key. The key stays for the others.") {
                        ForEach(store.held) { key in
                            SheetRow(icon: "key", title: AccessTab.accountTitle(key), detail: AccessTab.keyDetail(key) { kithAgo($0, now: $1) }) {
                                if store.removing.contains("key/" + key.profile) {
                                    ProgressView().controlSize(.small)
                                } else {
                                    IconButton("Remove", systemImage: "trash") { Task { await store.revoke(key) } }
                                        .disabled(model.isOffline)
                                }
                            }
                        }
                    }
                }
            }
            if model.isOwner, !store.keysHidden {
                CardSection {
                    Button { giving = true } label: {
                        SheetRow(icon: "plus", title: "Give it a key", chevron: true)
                    }
                    .buttonStyle(.plain)
                    .disabled(model.isOffline)
                }
            }
            if let error = store.removeError {
                Text("Not removed: \(error)").font(.footnote).foregroundStyle(Palette.danger)
            }
        }
        .sheet(isPresented: $giving) { GiveKeySheet(store: store, adding: demoAdding) }
        #if DEBUG
        .onAppear { if DemoScreens.name == "agent-keys-give" || DemoScreens.name == "agent-keys-new" { giving = true } }
        #endif
    }

    private var demoAdding: Bool {
        #if DEBUG
        return DemoScreens.name == "agent-keys-new"
        #else
        return false
        #endif
    }
}
