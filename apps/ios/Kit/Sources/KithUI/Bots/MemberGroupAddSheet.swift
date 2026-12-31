import KithKit
import SwiftUI

/// "Add to 5 Dec demo" for an invited person (designer K['jvadd']): who is in the group, the agents Kai shared with her to bring
/// in, Kai's own agents that are here already, and whose account her runs are on. "Invite someone" asks the owner to let a person in.
struct MemberGroupAddSheet: View {
    let roomId: String
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var usage: [HostContract.MyUsageAgent] = []
    @State private var inviting = false

    private var room: HostContract.MyRoom? { model.myRooms[roomId] }
    private var name: String { room?.name ?? "this group" }
    private var owner: String { model.groupOwner(roomId) }

    var body: some View {
        let agents = model.groupAgents(roomId)
        let shared = MemberGroupLogic.sharedRows(granted: model.hello?.grantedAgents ?? [], agents: agents,
                                                 added: model.roomAgentsAdded[roomId] ?? [], working: model.roomAgentsWorking[roomId] ?? [])
        let theirs = MemberGroupLogic.ownerRows(owner: owner, agents: agents)
        CardForm {
            if model.isOffline { Text("\(model.hostName) is offline.").kithText(.secondary).foregroundStyle(Palette.muted) }
            CardSection("People") {
                GroupSheetRow(title: owner, detail: "Owner") { PersonFace(name: owner, id: "owner", size: 28, picture: model.picture(model.face(PersonSky.ownerSeed, name: owner, in: roomId), in: roomId), sky: model.face(PersonSky.ownerSeed, name: owner, in: roomId).sky) } trailing: { EmptyView() }
                // The host refuses anyone who holds none of the room's agents, so the row is not offered to them.
                if RoomInviteLogic.canInvite(agents: agents) {
                    Button { inviting = true } label: {
                        GroupSheetRow(title: "Invite someone", detail: RoomInviteLogic.rowSubtitle(owner: owner)) {
                            Image(systemName: "plus").font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.ink)
                                .frame(width: 28, height: 28).background(Palette.bubbleAgent, in: Circle())
                        } trailing: { EmptyView() }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(model.isOffline)
                }
            }
            CardSection("Agents shared with you", footer: MemberGroupLogic.addFooter(owner: owner)) {
                ForEach(shared) { row in
                    GroupSheetRow(title: row.name, detail: row.line) { PersonChatAgentFace(agent: row.id, name: row.name, size: 28, color: model.bots[row.id]?.avatarColor ?? "") } trailing: {
                        trailing(row)
                    }
                }
                ForEach(theirs) { row in
                    GroupSheetRow(title: row.name, detail: row.line) { PersonChatAgentFace(agent: row.id, name: row.name, size: 28, color: model.bots[row.id]?.avatarColor ?? "") } trailing: { EmptyView() }
                }
            }
            CardSection("Who pays") {
                GroupSheetRow(title: "Your runs here", detail: "On \(InviteeCrew.possessive(owner)) Claude account") { EmptyView() } trailing: {
                    if let line = MemberGroupLogic.limitLine(usage, agents: agents) { Text(line) }
                }
            }
            Button { dismiss() } label: {
                Text("Done").font(.body.weight(.semibold)).foregroundStyle(Palette.accent).frame(maxWidth: .infinity, minHeight: 44)
            }
            .buttonStyle(.plain)
        }
        .background(Palette.background)
        .safeAreaInset(edge: .top, spacing: 0) { ModalHeader("Add to \(name)") }
        .task { await loadUsage() }
        .kithSheet(isPresented: $inviting) { MemberInviteSheet(roomId: roomId) }
    }

    @ViewBuilder private func trailing(_ row: GroupAddRow) -> some View {
        switch row.trailing {
        case .nothing: EmptyView()
        case .inGroup: Text("In group")
        case .working: ProgressView().controlSize(.small)
        case .add:
            pill("Add", filled: true) { Task { await model.addRoomAgent(row.id, to: roomId) } }
        case .remove:
            pill("Remove", filled: false) { Task { await model.removeRoomAgent(row.id, from: roomId) } }
        }
    }

    private func pill(_ title: String, filled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: 13.5, weight: .semibold))
                .foregroundStyle(filled ? Palette.background : Palette.ink)
                .padding(.horizontal, 14).frame(minHeight: 44)
                .background(filled ? Palette.ink : Palette.bubbleAgent, in: Capsule())
        }
        .buttonStyle(.plain)
        .disabled(model.isOffline)
        .opacity(model.isOffline ? 0.4 : 1)
        .accessibilityLabel("\(title) \(name)")
    }

    /// Her per-agent limit, when the computer says it; an older host knows no `myUsage` and the amount stays out.
    private func loadUsage() async {
        #if DEBUG
        if DemoScreens.isInvitee { usage = model.groupAgents(roomId).compactMap(\.agent).map(DemoScreens.inviteeUsage); return }
        #endif
        guard let client = try? await model.ready() else { return }
        if let mine = try? await client.myUsage() { usage = mine.agents }
    }
}

/// One row of the + sheet: a face, the name and its line, and what is on the right.
private struct GroupSheetRow<Face: View, Trailing: View>: View {
    let title: String
    let detail: String
    @ViewBuilder let face: Face
    @ViewBuilder let trailing: Trailing

    var body: some View {
        HStack(spacing: 12) {
            face
            SheetRow(title: title, detail: detail)
            trailing.font(.system(size: 13)).foregroundStyle(Palette.muted).lineLimit(1)
        }
        .frame(minHeight: 44)
        .accessibilityElement(children: .contain)
    }
}
