import Testing
@testable import KithKit

@Test func listRowMenuByRole() {
    #expect(ChatMenu.row(isOwner: true, isGroup: false) == .owner)
    #expect(ChatMenu.row(isOwner: true, isGroup: true) == .owner)
    #expect(ChatMenu.row(isOwner: false, isGroup: false) == .markRead)
    // The host refuses markRead on a room for a member.
    #expect(ChatMenu.row(isOwner: false, isGroup: true) == .none)
}

@Test func threadMenuByRole() {
    #expect(ChatMenu.thread(isOwner: true, isReadOnly: false, isGroup: true, isMyRoom: false) == .owner)
    #expect(ChatMenu.thread(isOwner: true, isReadOnly: false, isGroup: false, isMyRoom: false) == .owner)
    #expect(ChatMenu.thread(isOwner: false, isReadOnly: false, isGroup: true, isMyRoom: true) == .leave)
    #expect(ChatMenu.thread(isOwner: false, isReadOnly: false, isGroup: true, isMyRoom: false) == .none)
    #expect(ChatMenu.thread(isOwner: false, isReadOnly: false, isGroup: false, isMyRoom: false) == .newSession)
    #expect(ChatMenu.thread(isOwner: false, isReadOnly: true, isGroup: false, isMyRoom: false) == .none)
    #expect(ChatMenu.thread(isOwner: true, isReadOnly: true, isGroup: false, isMyRoom: false) == .none)
}
