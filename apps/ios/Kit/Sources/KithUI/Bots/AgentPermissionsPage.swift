import KithKit
import SwiftUI

/// The "Asks before" page, pushed from the Rules section of Advanced: the mode, then what the person always allowed.
/// Read-only apart from the mode (a host setter today) and Remove on an owner's own rule.
struct AgentPermissionsPage: View {
    let name: String
    let store: AccessStore
    let kith: KithInfoStore?
    /// Opens the agent's chat with a draft in its box; nothing is sent.
    let ask: (String) -> Void
    /// Where Back goes when a host shows the page by its own state rather than a push; nil dismisses.
    var goBack: (() -> Void)?
    var back: String? = "Advanced"
    @Environment(BotStore.self) private var model

    var body: some View {
        InnerPage("Asks before", back: back) {
            TileIcon(systemName: "checkmark.shield").frame(width: 36, height: 36)
        } context: {
            PageContextLine(name)
        } content: {
            modes
            if let rules = store.rules {
                ForEach(AgentPermissions.groups(rules: rules)) { group in section(group) }
            } else {
                switch store.allowed {
                case .hidden: EmptyView()
                case .loading: PageSection("Allowed without asking") { PageSkeleton(rows: 2) }
                case .failed:
                    PageSection("Allowed without asking") {
                        PageErrorLine("Couldn't read the allowed list.") { Task { await store.load() } }
                    }
                case .loaded(let list):
                    ForEach(AgentPermissions.groups(allowed: list, ago: { kithAgo($0, now: $1) })) { group in
                        section(group, unreadable: list.error != nil)
                    }
                }
            }
            if let failed = store.failedRule {
                PageErrorLine("Couldn't remove \(failed.label).") { Task { await store.remove(ruleId: failed.id, label: failed.label) } }
            }
            PageGrid {
                PageRow(title: "Ask \(name) to change these", subtitle: "", trailing: .chevron,
                        open: { ask("I want to change what you're allowed to do: ") }) {
                    TileIcon(systemName: "sparkles")
                }
            }
        }
        .onBack { goBack?() }
        .environment(\.cardStyle, .outlined)
    }

    /// Claude Code's permission modes, written through to Kith; the chosen one carries the check.
    @ViewBuilder private var modes: some View {
        if let kith, let info = kith.info {
            let current = HqSetting.permissionMode(info.permissionMode ?? "auto")
            let known = HqSetting.permissionModes.contains { $0.id == current }
                ? HqSetting.permissionModes : HqSetting.permissionModes + [(id: current, label: HqSetting.permissionLabel(current))]
            PageGrid {
                ForEach(known, id: \.id) { mode in
                    PageRow(title: AgentPermissions.modeName(mode.id), subtitle: AgentPermissions.modeLine(mode.id) ?? "",
                            trailing: mode.id == current ? .done(label: "Selected") : .none,
                            open: {
                                guard mode.id != current else { return }
                                Task { await kith.setPermission(mode.id) }
                            }) { TileIcon(systemName: mode.id == "bypassPermissions" ? "nosign" : "checkmark.shield") }
                        .disabled(kith.savingPermission || model.isOffline)
                }
            }
            if kith.permissionError != nil { PageErrorLine("Couldn't change what it asks before.") }
        }
    }

    @ViewBuilder private func section(_ group: PermissionGroup, unreadable: Bool = false) -> some View {
        PageSection(group.title) {
            if group.lines.isEmpty && !unreadable {
                PageEmptyLine(group.emptyNote)
            } else {
                PageGrid {
                    ForEach(group.lines) { line in
                        let sub = [line.source, line.detail].compactMap { $0 }.joined(separator: " · ")
                        SettingRow(line.text, subtitle: sub.isEmpty ? nil : sub, icon: Self.icon(group.id, line.text)) {
                            if line.removable { remove(line) }
                        }
                    }
                }
            }
            if unreadable { PageErrorLine("Some rules couldn't be read.") }
            if let footer = group.footer { PageFooter(footer) }
        }
    }

    /// The tool the rule is about: a terminal for commands, a document for reads, the group's own sign otherwise.
    private static func icon(_ group: String, _ rule: String) -> String {
        if group == "deny" { return "nosign" }
        if rule.hasPrefix("Bash") { return "terminal" }
        if rule.hasPrefix("Read") { return "doc.text" }
        return group == "ask" ? "questionmark.circle" : "checkmark.shield"
    }

    @ViewBuilder private func remove(_ line: PermissionLine) -> some View {
        if store.removing.contains(line.id) {
            ProgressView().controlSize(.small)
        } else {
            IconButton("Remove", systemImage: "trash") {
                Task { await store.remove(ruleId: AgentPermissions.ruleId(line), label: line.text) }
            }
            .disabled(model.isOffline)
        }
    }
}
