import KithKit
import SwiftUI

#if DEBUG

/// The sheets of the `room-add` and `room-info` demos, over the room the app has open.
public struct DemoRoomSheet: View {
    let store: BotStore
    let screen: String

    public init(store: BotStore, screen: String) {
        self.store = store
        self.screen = screen
    }

    public var body: some View {
        Group {
            if screen.hasPrefix("invitee-group-people-info") {
                MemberRoomInfoView(roomId: DemoScreens.inviteeGroupId)
            } else if screen == "invitee-group-people-card" {
                PersonCardSheet(face: store.face("p_0000000000000001", name: "Ines Duarte", in: DemoScreens.inviteeGroupId), room: DemoScreens.inviteeGroupId)
            } else if screen == "invitee-group-add" {
                MemberGroupAddSheet(roomId: DemoScreens.inviteeGroupId)
            } else if screen == "invitee-group-invite" {
                MemberInviteSheet(roomId: DemoScreens.inviteeGroupId)
            } else if screen == "room-add", let group = store.bots[DemoScreens.roomId] {
                AddToRoomSheet(group: group, pick: "bg_grok")
            } else if screen.hasPrefix("room-new"), let group = store.bots[DemoScreens.roomId] {
                GroupEditorView(members: screen == "room-new-picked" ? Array(group.members.filter { store.bots[$0]?.botGuest == nil && store.bots[$0]?.hqAgent != nil }.prefix(1)) : [])
            } else if screen == "room-editor-people", let group = store.bots[DemoScreens.roomId] {
                // The editor reads its group once, in init: wait for the room rather than open as "New group chat".
                GroupEditorView(group: group)
            } else {
                RoomInfoView(groupId: DemoScreens.roomId, opened: screen == "room-info-bot" ? "bg_grok" : nil)
            }
        }
        .environment(store)
        .tint(Palette.accent)
    }
}

#endif
