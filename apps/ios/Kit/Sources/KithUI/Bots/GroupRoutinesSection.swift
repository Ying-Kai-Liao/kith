import KithKit
import SwiftUI

/// Room info > Routines, after Agents: the group's routines in the rows used everywhere ("Role · last run"), and Add a
/// routine. Hidden until the host has said it keeps group routines. The owner's alone: only the owner gets a store.
struct GroupRoutinesSection: View {
    let store: GroupRoutinesStore
    let open: (String) -> Void
    let add: () -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        if store.showsRoutines {
            let roles = store.view
            PageSection("Routines", accessory: {
                if !store.routines.isEmpty { PageSectionCount(text: "\(store.routines.count)") }
            }) {
                PageGrid {
                    ForEach(store.routines, id: \.id) { routine in
                        GroupRoutineRow(routine: routine, roles: roles, open: { open(routine.id) })
                    }
                    PageRow(title: "Add a routine", subtitle: "", trailing: .chevron, open: model.isOffline ? nil : add) {
                        TileIcon(systemName: "plus")
                    }
                }
            }
        }
    }
}

/// Rows among the Agents for a role nobody holds, only while a routine needs it: "Nobody now" and Choose.
struct GroupEmptyRoleRows: View {
    let store: GroupRoutinesStore
    let choose: (GroupRole) -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        ForEach(store.view.choosable.filter { $0.holder == nil }) { role in
            PageRow(title: role.name, subtitle: "Nobody now", trailing: .pill("Choose") { choose(role) }) {
                GroupRoleFace(holder: nil)
            }
            .disabled(model.isOffline)
        }
    }
}

/// The sheets of a room's routines and roles, opened from Room info: New routine, and the role sheet.
struct GroupRoutineSheets: ViewModifier {
    let store: GroupRoutinesStore?
    let group: Bot?
    @Binding var creating: Bool
    @Binding var choosing: GroupRole?
    @Environment(BotStore.self) private var model

    func body(content: Content) -> some View {
        content
            .kithSheet(isPresented: $creating) {
                if let store, let group {
                    GroupRoutineSheet(store: store, group: group, changed: { Task { await store.load() } }).environment(model)
                }
            }
            .kithSheet(item: $choosing) { role in
                if let store, let group {
                    GroupRoleSheet(store: store, group: group, role: role, changed: { Task { await store.load() } }).environment(model)
                }
            }
    }
}

/// An agent's page in the group: the roles to give it or take back. A tap on a role it holds takes the role back, except
/// Lead, which is only handed over; on any other, gives it here (moving it from whoever has it). New role names one and
/// gives it here. The owner's alone.
struct GroupAgentRolesSection: View {
    let store: GroupRoutinesStore
    let agent: Bot
    let roomName: String
    @Environment(BotStore.self) private var model
    @State private var naming = false
    @State private var error: String?

    var body: some View {
        let roles = store.view
        PageSection("Role in \(roomName)") {
            VStack(alignment: .leading, spacing: 8) {
                PageGrid {
                    ForEach(roles.choosable) { role in
                        let mine = role.holder == agent.id
                        PageRow(title: role.name, subtitle: subtitle(role, mine: mine, roles), trailing: mine ? .done(label: "Has it") : .none,
                                open: model.isOffline || !role.canToggle(for: agent.id) ? nil : { toggle(role, mine: mine) }) {
                            GroupRoleFace(holder: role.holder)
                        }
                    }
                    PageRow(title: "New role", subtitle: "", trailing: .chevron, open: model.isOffline ? nil : { naming = true }) {
                        TileIcon(systemName: "plus")
                    }
                }
                if let error { PageErrorLine(error) }
                PageFooter("Choosing a role someone else has moves it to \(agent.name).")
            }
        }
        .kithSheet(isPresented: $naming) {
            GroupNewRoleSheet(store: store, agent: agent).environment(model)
        }
    }

    private func subtitle(_ role: GroupRole, mine: Bool, _ roles: GroupRoles) -> String {
        if mine { return roles.routineCount(of: role.id) }
        return roles.whoLine(role: role.id) { model.bots[$0]?.name ?? $0 }
    }

    private func toggle(_ role: GroupRole, mine: Bool) {
        error = nil
        Task {
            do { try await store.setRole(role.name, agent: mine ? nil : agent.id) } catch where error.isCancellation {
            } catch { self.error = error.localizedDescription }
        }
    }
}
