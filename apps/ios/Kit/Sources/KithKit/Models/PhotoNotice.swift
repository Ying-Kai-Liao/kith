import Foundation

/// "Everyone in your groups now sees your photo": a group's one quiet line, told once per account on a device
/// (`SharedStore.Context.photoTold`). Not a message. Mac and web follow the same rule.
public enum PhotoNotice {
    public static let words = "Everyone in your groups now sees your photo"
    public static let change = "Change photo"

    /// Whether this group shows the reader's own photo. `unknown` is a list that isn't a live answer of this
    /// connection: no line starts on it, and one already up stays.
    public enum Here: Equatable, Sendable { case yes, no, unknown }

    /// An invited person: her own entry in `myRooms` carries the photo. A host before photos sends none.
    public static func member(_ room: HostContract.MyRoom, live: Bool) -> Here {
        guard live else { return .unknown }
        return room.members?.contains { $0.you && $0.photo != nil } == true ? .yes : .no
    }

    /// The owner: the computer holds the owner's photo and someone else is in the group now.
    public static func owner(photo: String?, enabled: Bool, stays: [RoomStay], live: Bool) -> Here {
        guard live else { return .unknown }
        return photo != nil && enabled && stays.contains { $0.leftGen == nil } ? .yes : .no
    }
}

/// The open chat's line, held by that chat's view: it lasts until the chat is left.
public struct PhotoNoticeSession: Equatable, Sendable {
    /// Where a counted line stays: everything newer goes under it.
    public struct Mark: Equatable, Sendable {
        /// The newest entry's time when it was counted.
        public var after: Int64
        /// Messages still on their way then: they carry this phone's clock, and stay above the line.
        public var pending: Set<String>

        public init(after: Int64, pending: Set<String> = []) {
            self.after = after
            self.pending = pending
        }
    }

    /// The chat the line is up in; nil while there is none.
    public private(set) var chat: String?
    /// Nil until counted: the line follows the newest message.
    public private(set) var mark: Mark?

    public init() {}

    /// `told`: this account has read it, here or in the name step.
    public mutating func update(chat: String, here: PhotoNotice.Here, told: Bool) {
        if self.chat != nil, self.chat != chat { self = PhotoNoticeSession() }
        if self.chat == nil {
            if here == .yes, !told { self.chat = chat }
        } else if here == .no || (told && mark == nil) {
            self = PhotoNoticeSession()
        }
    }

    /// It has been on screen long enough, or its button was pressed.
    public mutating func count(_ mark: Mark) {
        guard chat != nil, self.mark == nil else { return }
        self.mark = mark
    }

    /// The row the line goes before, `rows` being each row's time and, for an unsent message, its id.
    public func index(in rows: [(date: Int64?, unsent: String?)]) -> Int {
        guard let mark else { return rows.count }
        return rows.firstIndex { row in
            if let id = row.unsent { return !mark.pending.contains(id) }
            return row.date.map { $0 > mark.after } == true
        } ?? rows.count
    }
}

/// One unbroken second on screen.
public struct PhotoNoticeDwell: Sendable {
    public static let needed: Duration = .seconds(1)
    private var since: ContinuousClock.Instant?

    public init() {}

    /// True once it has been visible for `needed` without a break.
    public mutating func tick(visible: Bool, at now: ContinuousClock.Instant) -> Bool {
        guard visible else {
            since = nil
            return false
        }
        let start = since ?? now
        since = start
        return start.duration(to: now) >= Self.needed
    }
}
