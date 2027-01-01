import KithKit
import SwiftUI
import UIKit

/// An invited person's room (SPEC §8-§10): its info with Leave, the one neutral closed state, the two opening lines and
/// "Asked <agent>". The room itself is the ordinary group chat; these are the parts only a person sees. The closed
/// state also covers an agent's chat that was taken away.

/// Keeps an open room fresh: the host pushes nothing to people, so it is read on open, on foreground and every few seconds.
private struct MemberRoomRefresh: ViewModifier {
    let botId: String
    @Environment(BotStore.self) private var model
    @Environment(\.scenePhase) private var scenePhase

    func body(content: Content) -> some View {
        content.task(id: scenePhase) {
            guard model.myRooms[botId] != nil, scenePhase == .active else { return }
            while !Task.isCancelled {
                // The list first: a new stay drops the old messages before the room is read again.
                await model.refreshMyRooms()
                await model.loadRoom(botId)
                // Their own marker: the list above just said what is still unread, and the room is open.
                if (model.myRooms[botId]?.unread ?? 0) > 0 { model.markRead(botId) }
                try? await Task.sleep(for: .seconds(8))
            }
        }
    }
}

extension View {
    func memberRoomRefresh(_ botId: String) -> some View { modifier(MemberRoomRefresh(botId: botId)) }
}

/// Room info for a person: the room's people and agents, whose room it is, and Leave.
struct MemberRoomInfoView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    let roomId: String
    @State private var leaving = false
    @State private var muteFailed = false

    private var room: HostContract.MyRoom? { model.myRooms[roomId] }
    private var name: String { room?.name ?? model.bots[roomId]?.name ?? "Room" }

    /// The group's picture and everyone in it, yourself after the owner. A computer too old to list members shows none.
    @ViewBuilder private var people: some View {
        let others = model.groupFaces(roomId)
        if let room, room.members?.isEmpty == false {
            VStack(spacing: 8) {
                if let group = model.bots[roomId], let tiles = model.groupTiles(group) { GroupPicture(tiles: tiles, size: 84) }
                Text(WhoIsIn.line(people: room.members?.count ?? 0, agents: MemberRoomLogic.agentNames(room).count))
                    .kithText(.secondary).foregroundStyle(Palette.muted)
            }
            .frame(maxWidth: .infinity)
            Text("People").font(KithFonts.inter(13, semibold: true, relativeTo: .footnote)).foregroundStyle(Palette.ink).padding(.leading, 4)
            VStack(spacing: 0) {
                let owner = others.first { $0.id == PersonSky.ownerSeed }
                if let owner { PersonMemberRow(face: owner, room: roomId) }
                if let me = room.members?.first(where: \.you) {
                    PersonMemberRow(face: model.ownFace(in: roomId, name: PersonName.shown(me.name, id: me.key)), room: roomId, you: true)
                }
                ForEach(others.filter { $0.id != PersonSky.ownerSeed }) { PersonMemberRow(face: $0, room: roomId) }
            }
            .overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
        }
    }

    /// Their own mute of this group. A computer that can't mute sends no `muted`, and there is no switch.
    @ViewBuilder private func notifications(muted: Bool) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            SettingToggleRow("Notifications", subtitle: "New messages in \(name)", icon: "bell", isOn: Binding(get: { !muted }, set: { on in
                muteFailed = false
                Task { muteFailed = !(await model.setRoomMuted(roomId, !on)) }
            }), wraps: true)
            if muteFailed {
                Text("Couldn't change notifications. Try again.").kithText(.secondary).foregroundStyle(Palette.danger).padding(.horizontal, 4)
            }
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(name) {}
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    people
                    Text("Agents").font(KithFonts.inter(13, semibold: true, relativeTo: .footnote)).foregroundStyle(Palette.ink).padding(.leading, 4)
                    VStack(spacing: 0) {
                        ForEach(model.groupAgents(roomId)) { agent in
                            let look = model.agentLook(agent.id, in: roomId)
                            HStack(spacing: 14) {
                                PersonChatAgentFace(agent: agent.id, name: agent.name, size: 32, source: look.source, color: look.color)
                                    .accessibilityHidden(true)
                                Text(agent.name).kithText(.agentName).foregroundStyle(Palette.ink)
                                Spacer()
                                Text("Answers when @'d").kithText(.secondary).foregroundStyle(Palette.muted)
                            }
                            .padding(.horizontal, 14).frame(minHeight: 56)
                            if agent.id != model.groupAgents(roomId).last?.id { Divider().padding(.leading, 14) }
                        }
                    }
                    .overlay(RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous).strokeBorder(Palette.border, lineWidth: 1))
                    Text(MemberRoomLogic.ownerLine(room: name, owner: MemberRoomLogic.ownerName(room))).kithText(.secondary).foregroundStyle(Palette.muted).padding(.horizontal, 4)
                    if let muted = room?.muted { notifications(muted: muted) }
                    Button { leaving = true } label: {
                        Text("Leave \(name)").font(.system(size: 17, weight: .semibold)).foregroundStyle(Palette.danger)
                            .frame(maxWidth: .infinity, minHeight: 48)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 20).padding(.bottom, 24)
            }
        }
        .background(Palette.background)
        .kithDialog(MemberRoomLogic.leaveTitle(room: name), isPresented: $leaving, message: MemberRoomLogic.leaveMessage(room: name, owner: MemberRoomLogic.ownerName(room))) {
            [DialogAction("Leave", destructive: true) {
                Task { await model.leaveRoom(roomId); dismiss() }
            }]
        }
    }
}

/// Covers an open chat once it has ended for this person (see `BotStore.closedLine`).
struct ChatClosedCover: View {
    let botId: String
    @Environment(BotStore.self) private var model

    var body: some View {
        if let line = model.closedLine(botId) { MemberRoomClosed(botId: botId, line: line) }
    }
}

/// One neutral state for a chat that is gone. For a room (left on another device, removed, or closed) the app can't
/// tell which, and doesn't guess.
struct MemberRoomClosed: View {
    let botId: String
    let line: String
    @Environment(BotStore.self) private var model
    @Environment(AccountStore.self) private var accounts: AccountStore?

    var body: some View {
        VStack(spacing: 14) {
            Text(line).kithText(.body).foregroundStyle(Palette.ink).multilineTextAlignment(.center).padding(.horizontal, 32)
            Button { accounts?.closeChat(botId, on: model.computer.id) } label: {
                Text("Back").font(.system(size: 17, weight: .semibold)).foregroundStyle(Palette.ink)
                    .padding(.horizontal, 28).frame(minHeight: 48)
                    .overlay(Capsule().strokeBorder(Palette.border, lineWidth: 1))
            }
            .buttonStyle(.plain)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.background)
        // Nothing under the cover can be reached: not by VoiceOver, and not by a keyboard still open on a half-typed message.
        .accessibilityAddTraits(.isModal)
        .onAppear { UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil) }
    }
}

/// The two opening lines at the top of a person's history, once no older page is left.
struct MemberStartLines: View {
    let room: String
    let owner: String

    var body: some View {
        VStack(spacing: 2) {
            ForEach(MemberRoomLogic.startLines(room: room, owner: owner), id: \.self) { Text($0).font(.caption).foregroundStyle(Palette.muted) }
        }
        .frame(maxWidth: .infinity).padding(.vertical, 12)
        .accessibilityElement(children: .combine)
    }
}

/// "Asked planner" under the person's newest message that @'d an agent, until an agent reply lands.
struct AskedLine: View {
    let text: String

    var body: some View {
        Text(text).font(.caption).foregroundStyle(Palette.muted).frame(maxWidth: .infinity, alignment: .trailing).padding(.trailing, 16)
    }
}
