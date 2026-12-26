import KithKit
import SwiftUI

/// The words of the room-project pick (designer's spec, room-project/spec.md). No pronouns.
enum RoomProjectText {
    static let none = "Each agent's folder"
    static let noneDetail = "As each agent works alone"
    /// People get the project only while seated in the group, so the line names them only when there are some.
    static func footer(hasPeople: Bool) -> String {
        hasPeople
            ? "Every agent here works in it. People in the group can use it too, here and in 1:1 chats with your agents, while in the group."
            : "Every agent here works in it, and any you add later."
    }

    /// "Switch the room to kith?", or back to each agent's folder.
    static func confirmTitle(_ project: String?) -> String {
        "Switch the room to \(project ?? "each agent's folder")?"
    }

    /// "Ada and Remy start fresh sessions there. …", naming up to three agents, then "and N more".
    static func confirmBody(_ names: [String]) -> String {
        let who = names.isEmpty ? "The agents here" : joined(names)
        return "\(who) start fresh sessions there. The messages stay; anything running stops."
    }

    static func joined(_ names: [String]) -> String {
        if names.count > 3 { return names.prefix(3).joined(separator: ", ") + " and \(names.count - 3) more" }
        if names.count <= 1 { return names.first ?? "" }
        return names.dropLast().joined(separator: ", ") + " and " + names.last!
    }
}

/// Where a room's agents work: each in its own folder, or all in one Kith project. A room picks a project only (no
/// folder browsing): a project is what carries the context every agent there loads.
struct RoomProjectPicker: View {
    let current: PlaceFolder?
    let groupId: String
    /// Called with the project id, or nil for each agent's folder. The sheet closes after.
    let onChoose: (String?) -> Void

    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var projects: ProjectList?
    @State private var loadError: String?
    @State private var roomPeople: RoomPeopleStore?

    /// Someone is seated in the room now; the host's `rooms.people` setting off counts as nobody.
    private var hasPeople: Bool { roomPeople.map { $0.showsPeople && $0.stays.contains { $0.leftGen == nil } } ?? false }

    private var picked: String? { current?.inherited == false ? current?.project : nil }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Room project")
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    CardSection {
                        row(RoomProjectText.none, detail: RoomProjectText.noneDetail, icon: "folder", selected: current != nil && picked == nil) {
                            finish(nil)
                        }
                    }
                    projectsSection
                    if let loadError {
                        VStack(alignment: .leading, spacing: 8) {
                            Text(loadError).font(.footnote).foregroundStyle(Palette.danger)
                            Button("Try again") { Task { await load(refresh: true) } }
                                .font(.footnote).foregroundStyle(Palette.accent)
                        }
                    }
                }
                .font(.body)
                .padding(20)
            }
        }
        .background(Palette.background)
        .task { await load() }
        .task {
            // Only the owner reads a room's people.
            guard model.isOwner else { return }
            let store = RoomPeopleStore(room: groupId, store: model)
            roomPeople = store
            await store.load()
        }
    }

    @ViewBuilder private var projectsSection: some View {
        if let projects {
            if projects.projects.isEmpty {
                Text(projects.error.map { "Kith projects aren't available: \($0)" } ?? "No Kith projects yet.")
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
            } else {
                CardSection("Projects", footer: RoomProjectText.footer(hasPeople: hasPeople)) {
                    ForEach(projects.projects) { project in
                        row(project.id,
                            detail: project.exists ? project.path.map { ($0 as NSString).abbreviatingWithTildeInPath } : "Not on this computer",
                            icon: "arrow.triangle.branch", selected: picked == project.id, disabled: !project.exists) { finish(project.id) }
                    }
                }
            }
        } else if loadError == nil {
            Spinner(size: 20).frame(maxWidth: .infinity)
        }
    }

    private func finish(_ project: String?) {
        onChoose(project)
        dismiss()
    }

    private func row(_ title: String, detail: String?, icon: String, selected: Bool, disabled: Bool = false,
                     action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Image(systemName: icon).foregroundStyle(selected ? Palette.accent : Palette.secondary).frame(width: 22)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).foregroundStyle(Palette.text).lineLimit(1)
                    if let detail {
                        Text(detail).font(.caption).foregroundStyle(Palette.secondary).lineLimit(1).truncationMode(.middle)
                    }
                }
                Spacer(minLength: 8)
                if selected { Image(systemName: "checkmark").foregroundStyle(Palette.accent) }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .disabled(disabled)
        .opacity(disabled ? 0.45 : 1)
    }

    private func load(refresh: Bool = false) async {
        loadError = nil
        #if DEBUG
        // The room-project shots have no host to list projects.
        if DemoScreens.name?.hasPrefix("room-project") == true {
            projects = ProjectList(projects: [HQProject(id: "kith"), HQProject(id: "launch-site"), HQProject(id: "kith-desktop-release-notes-and-screens")])
            return
        }
        #endif
        do {
            projects = try await model.projects(refresh: refresh)
        } catch {
            loadError = error.localizedDescription
            projects = projects ?? ProjectList()
        }
    }
}

/// The room-project sheet and, in a room with messages, the confirm before every agent there starts afresh. Shared by
/// the header chip and Room info's Project row.
struct RoomProjectPicking: ViewModifier {
    let groupId: String
    @Binding var isPresented: Bool
    @Environment(BotStore.self) private var model
    @State private var pending: Pending?

    struct Pending { let project: String? }

    func body(content: Content) -> some View {
        content
            .kithSheet(isPresented: $isPresented) {
                RoomProjectPicker(current: model.roomFolder(groupId), groupId: groupId) { project in
                    guard project != current else { return }
                    if model.chat(groupId).isEmpty {
                        apply(project)
                    } else {
                        // After the sheet has gone, or the dialog would have nothing to appear over.
                        Task {
                            try? await Task.sleep(for: .milliseconds(450))
                            pending = Pending(project: project)
                        }
                    }
                }
            }
            .kithDialog(RoomProjectText.confirmTitle(pending?.project),
                        isPresented: Binding(get: { pending != nil }, set: { if !$0 { pending = nil } }),
                        message: RoomProjectText.confirmBody(agentNames)) {
                [DialogAction("Switch") { if let pending { apply(pending.project) } }]
            }
            #if DEBUG
            .task {
                // The room-project shots: the sheet open, or the confirm for a switch to another project.
                guard DemoScreens.name == "room-project-sheet" || DemoScreens.name == "room-project-confirm" else { return }
                try? await Task.sleep(for: .seconds(1))
                if DemoScreens.name == "room-project-sheet" { isPresented = true } else { pending = Pending(project: "launch-site") }
            }
            #endif
    }

    /// The project the room works in now; nil when each agent works in its own folder.
    private var current: String? {
        let folder = model.roomFolder(groupId)
        return folder?.inherited == false ? folder?.project : nil
    }

    /// The owner's agents in the room: the ones the change restarts (outside bots keep working as they are).
    private var agentNames: [String] {
        model.bots[groupId].map { model.members(of: $0).map(\.name) } ?? []
    }

    private func apply(_ project: String?) {
        Task {
            do { try await model.setRoomProject(groupId, project: project) } catch {
                model.lastError = "Couldn't change the room's project: \(error.localizedDescription)"
            }
        }
    }
}

extension View {
    func roomProjectPicking(groupId: String, isPresented: Binding<Bool>) -> some View {
        modifier(RoomProjectPicking(groupId: groupId, isPresented: isPresented))
    }
}

extension PlaceFolder {
    /// The room chip's words and icon: the project, or each agent's folder when none is picked.
    var roomLabel: String { inherited ? RoomProjectText.none : name }
    var roomIcon: String { missing ? "exclamationmark.triangle.fill" : inherited ? "folder" : "arrow.triangle.branch" }
}

/// The room's project under the room name, the owner's alone: small and grey like a place's folder chip.
struct RoomProjectChip: View {
    let groupId: String
    @Environment(BotStore.self) private var model
    @State private var picking = false

    var body: some View {
        Group {
            if let folder = model.roomFolder(groupId) {
                Button { picking = true } label: {
                    HStack(spacing: 4) {
                        Image(systemName: folder.roomIcon).font(.system(size: 10))
                        Text(folder.roomLabel).lineLimit(1).truncationMode(.middle)
                        Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold))
                    }
                    .kithText(.secondary)
                    // Place text is small grey, never an accent colour (DESIGN.md v2); muted further while nothing is picked.
                    .foregroundStyle(folder.missing ? Palette.warning : folder.inherited ? Palette.tertiary : Palette.muted)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(folder.inherited ? "Room project: each agent's folder. Choose a project" : "Room project: \(folder.name). Change")
            }
        }
        .roomProjectPicking(groupId: groupId, isPresented: $picking)
    }
}
