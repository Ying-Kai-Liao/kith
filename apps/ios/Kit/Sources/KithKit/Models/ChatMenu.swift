import Foundation

/// What the long-press and ••• menus offer on a computer the viewer doesn't own. The host refuses every owner action from
/// a member (serve/host/src/api/roles.rs: only the person's own chat falls to `own_bot`, a room to `room_member_may`), so a
/// member is offered only what the host lets through. The Mac does the same (ChatWindow.tsx `botActions`).
public enum ChatMenu {
    /// A chat list row's long-press.
    public enum Row: Equatable {
        /// The owner's own computer: the whole menu (outside bots keep their own, smaller one).
        case owner
        /// Mark as read, nothing else: a member's own agent chat.
        case markRead
        /// Nothing: `markRead` on a room is refused for a member (a room has no person, so it never reaches `own_bot`).
        case none
    }

    public static func row(isOwner: Bool, isGroup: Bool) -> Row {
        if isOwner { return .owner }
        return isGroup ? .none : .markRead
    }

    /// A chat's ••• menu, after the entries every viewer gets (Details, Fold long replies).
    public enum Thread: Equatable {
        case owner
        /// A room the viewer is in: Leave.
        case leave
        /// A member's own agent chat: New session (the host allows it, `own_bot`).
        case newSession
        case none
    }

    public static func thread(isOwner: Bool, isReadOnly: Bool, isGroup: Bool, isMyRoom: Bool) -> Thread {
        // An outside bot's chat is read along only, for owner and member alike.
        if isReadOnly { return .none }
        if isOwner { return .owner }
        // A room the viewer left or was removed from (or an older host with no `myRooms`) has nothing to leave.
        if isGroup { return isMyRoom ? .leave : .none }
        return .newSession
    }
}
