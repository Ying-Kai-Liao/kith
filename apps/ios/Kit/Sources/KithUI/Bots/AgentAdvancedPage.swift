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
}

/// The agent page's Advanced page (Mac agent board, "Advanced"): Rules, how it thinks, Keys, the switches, then what it
/// is made of. Model, effort and engine are written through to kith and show kith's answer, not the pick. Asks before,
/// Accounts and Keys push their own pages. Skills and tools are view only: changes go through builder.
struct AgentAdvancedPage: View {
    let name: String
    @Binding var draft: BotDraft
    let kith: KithInfoStore?
    let access: AccessStore?
    let shown: BotSections
    let open: (AgentSubpage) -> Void
    /// Back to the agent page.
    let goBack: () -> Void
    /// Puts a draft in builder's chat; nil when this computer has no builder.
    let askBuilder: ((String) -> Void)?
    /// Puts a draft in this agent's own chat; nothing is sent.
    let askAgent: (String) -> Void
    let rules: AgentAdvancedRules
    @Environment(BotStore.self) private var model

    var body: some View {
        InnerPage("Advanced", back: name) {
            TileIcon(systemName: "slider.horizontal.3").frame(width: 36, height: 36)
        } context: {
            PageContextLine(model.hostName)
        } content: {
            PageGrid {
                PageRow(title: "Ask \(name) to change these", subtitle: "", trailing: .chevron,
                        open: { askAgent("I want to change how you work: ") }) { TileIcon(systemName: "sparkles") }
            }
            if !lowerHalfOnly {
                limits
                thinking
            }
            keys
            switches
            workspace
            about
            madeOf
        }
        .onBack(goBack)
        .environment(\.cardStyle, .outlined)
        .environment(\.noteLines, 3)
    }

    // MARK: Rules

    /// Instructions, asks before and limit: all of it reachable from here.
    @ViewBuilder private var limits: some View {
        PageSection("Rules") {
            PageGrid {
                if let prompt = rules.rolePrompt {
                    PageInstructionsRow(text: prompt)
                } else {
                    PageRow(title: "Instructions", subtitle: "Rules that always apply",
                            trailing: .chevron, open: rules.editInstructions) { TileIcon(systemName: "doc.text") }
                }
                valueRow("Asks before", icon: "checkmark.shield", value: rules.asksBefore, enabled: access?.available != false) { open(.permissions) }
                valueRow("Limit", icon: "gauge.with.dots.needle.33percent", value: rules.limit, enabled: rules.limitEnabled, action: rules.editLimit)
            }
        }
    }

    /// A row with its value and a chevron at the right, that opens a page or an editor.
    private func valueRow(_ title: String, icon: String, value: String, enabled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            SettingRow(title, icon: icon) {
                HStack(spacing: 6) {
                    Text(value).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                }
            }
        }
        .buttonStyle(PageRowPressStyle())
        .disabled(!enabled)
    }

    // MARK: How it thinks

    @ViewBuilder private var thinking: some View {
        PageSection("How it thinks") {
            if let kith {
                PageGrid {
                    HqSettingsRows(store: kith, showsPermission: false, showsCallModel: false, page: true)
                        .disabled(model.isOffline)
                    valueRow("Accounts", icon: "person.crop.circle", value: "", enabled: !model.isOffline) { open(.accounts) }
                }
                if model.isOffline { PageFooter("\(model.hostName) is offline, so these can't change now.") }
            } else {
                PageEmptyLine("Engine, model and effort come from Kith on the computer.")
            }
        }
    }

    // MARK: Keys and switches

    private var keys: some View {
        PageGrid {
            valueRow("Keys", icon: "key", value: keysValue, enabled: access?.available != false) { open(.keys) }
        }
    }

    private var switches: some View {
        PageGrid {
            SettingToggleRow("Notifications", subtitle: "When it needs you or finishes", icon: "bell",
                             isOn: Binding(get: { draft.notify ?? true }, set: { draft.notify = $0 }))
            if model.screen != nil {
                SettingToggleRow("Use the computer",
                                 subtitle: model.screen?.controlReady != true
                                     ? "Set up Computer access in Kith on that computer first."
                                     : "Let it see the screen and use the mouse and keyboard.",
                                 icon: "cursorarrow",
                                 isOn: Binding(get: { draft.computer ?? false }, set: { draft.computer = $0 }))
            }
        }
    }

    // MARK: Where it works, About, made of

    /// Where it works: the computer, folder and default project, as the settings form has always drawn them.
    private var workspace: some View {
        BotSettingsForm(draft: $draft, error: nil, scrolls: false, part: .workspace, shown: shown, kith: kith)
    }

    @ViewBuilder private var about: some View {
        if let kith {
            KithVersionSection(store: kith)
        }
    }

    @ViewBuilder private var madeOf: some View {
        if let info = kith?.info {
            KithMadeOf(info: info, showsEngine: false)
            PageGrid {
                PageRow(title: "Ask builder", subtitle: askBuilder == nil ? "builder isn't on this computer" : "", trailing: .chevron,
                        open: { askBuilder?("I want to change \(name)'s skills or tools: ") }) { TileIcon(systemName: "sparkles") }
                    .disabled(askBuilder == nil)
            }
            PageFooter("Skills and tools change through builder. It shows the change and waits for your Allow.")
        }
    }

    /// The `agent-advanced-more` shot draws only what is below the fold of `agent-advanced`.
    private var lowerHalfOnly: Bool {
        #if DEBUG
        return DemoScreens.name == "agent-advanced-more"
        #else
        return false
        #endif
    }

    private var keysValue: String {
        guard let access else { return "" }
        if case .loaded = access.keys { return access.held.isEmpty ? "None" : "\(access.held.count)" }
        return ""
    }
}

/// The role prompt as an Instructions row that opens the full text under it.
private struct PageInstructionsRow: View {
    let text: String
    @State private var open = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            PageRow(title: "Instructions", subtitle: open ? "" : "Rules that always apply", trailing: .chevron, open: {
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { open.toggle() }
            }) { TileIcon(systemName: "doc.text") }
            .accessibilityValue(open ? "Expanded" : "Collapsed")
            if open { MarkdownText(text).padding(.horizontal, 12) }
        }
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
            if let failed = store.failedKey {
                PageErrorLine("Couldn't remove \(AccessTab.accountTitle(failed)).") { Task { await store.revoke(failed) } }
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
