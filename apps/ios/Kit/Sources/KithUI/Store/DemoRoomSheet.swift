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
            if screen == "invitee-group-add" {
                MemberGroupAddSheet(roomId: DemoScreens.inviteeGroupId)
            } else if screen == "invitee-group-invite" {
                MemberInviteSheet(roomId: DemoScreens.inviteeGroupId)
            } else if screen == "room-add", let group = store.bots[DemoScreens.roomId] {
                AddToRoomSheet(group: group, pick: "bg_grok")
            } else if screen == "group-editor-people" {
                GroupEditorView(group: store.bots[DemoScreens.roomId])
            } else {
                RoomInfoView(groupId: DemoScreens.roomId, opened: screen == "room-info-bot" ? "bg_grok" : nil)
            }
        }
        .environment(store)
        .tint(Palette.accent)
    }
}

#endif
