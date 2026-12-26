import Testing
@testable import KithKit

@Test func listRowMenuByRole() {
    #expect(ChatMenu.row(isOwner: true, isGroup: false) == .owner)
    #expect(ChatMenu.row(isOwner: true, isGroup: true) == .owner)
    #expect(ChatMenu.row(isOwner: false, isGroup: false) == .markRead)
    // A member's markRead on a room moves only their own marker: offered like in an agent chat.
    #expect(ChatMenu.row(isOwner: false, isGroup: true) == .markRead)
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
