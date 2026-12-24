import Foundation

/// Taking back a sent message in a group room, and the row it leaves behind. The host
/// (serve/contract/host/contract.json `unsend`) lets the author of a sent room message unsend it for 600 s after it was
/// written; the row then stays with `data.status == "unsent"`, its words, files and reactions gone, for everyone.
/// A 1:1 chat is not here: there only a queued message is taken back, at any age (the status line's own button).
public enum RoomUnsend {
    /// createdAt + 600 s, from the contract's `unsend` doc. The host sends no deadline; it stays the judge and may refuse.
    public static let windowSeconds: TimeInterval = 600

    public static let unsentStatus = "unsent"
    public static let unsentLine = "Message unsent"

    /// A tombstone. A host before the tombstone never sends it.
    public static func isUnsent(_ entry: Entry) -> Bool {
        entry.kind == "user" && entry.data.status == unsentStatus
    }

    /// What a room's list row says when its last message was taken back.
    public static func preview(last: Entry?) -> String? {
        last.map(isUnsent) == true ? unsentLine : nil
    }

    /// Whether the viewer's own message offers Unsend now. `now` is read when the menu opens, so no timer runs per row.
    /// Not a local copy (still sending), not another's or an agent's, and not past the window.
    public static func canUnsend(_ entry: Entry, inGroupRoom: Bool, now: Date = Date()) -> Bool {
        guard inGroupRoom, entry.kind == "user", entry.data.status == "sent", !entry.id.hasPrefix("local-") else { return false }
        // Someone else's words (a person, a schedule, an outside bot) are never the viewer's to take back.
        guard entry.data.sender?.botId == nil, entry.promptSource() != .others, !entry.isRoomBotPost else { return false }
        return now.timeIntervalSince(entry.date) < windowSeconds
    }
}
