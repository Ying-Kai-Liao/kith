import Foundation

/// What an invite is for, shown to the invitee before they sign in: who invited them, to which computer, and which
/// agents and rooms they get, each with what it is good for.
public struct InvitePreview: Codable, Equatable, Sendable {
    public var inviterName: String
    public var computerName: String
    public var note: String?
    public var items: [InvitePreviewItem]
    /// When the invite stops working, if the preview says.
    public var expiresAt: Date?
    /// The cloud and the computer both keep profile photos; nil or false offers none.
    public var photos: Bool?

    public init(inviterName: String, computerName: String, note: String? = nil, items: [InvitePreviewItem], expiresAt: Date? = nil, photos: Bool? = nil) {
        self.inviterName = inviterName
        self.computerName = computerName
        self.note = note
        self.items = items
        self.expiresAt = expiresAt
        self.photos = photos
    }

    /// What a live invite from a Mac that sent no preview shows: "You're invited", nothing invented.
    public static let minimal = InvitePreview(inviterName: "", computerName: "", items: [])

    /// True when the preview carries no names (the minimal one).
    public var isMinimal: Bool { inviterName.isEmpty && computerName.isEmpty && items.isEmpty }
}

public struct InvitePreviewItem: Codable, Equatable, Sendable, Identifiable {
    public enum Kind: String, Codable, Sendable {
        case agent, room
    }

    /// What the person can do with an agent.
    public enum Level: String, Codable, Sendable {
        case ask, work

        /// The words the invite shows: never "chat".
        public var label: String { self == .ask ? "Can ask" : "Can work" }
    }

    public var kind: Kind
    public var id: String
    public var name: String
    /// One line on what it is good for.
    public var suitableFor: String
    /// Nil for a room, an older Mac or a level this version doesn't know.
    public var level: Level?

    public init(kind: Kind, id: String, name: String, suitableFor: String, level: Level? = nil) {
        self.kind = kind
        self.id = id
        self.name = name
        self.suitableFor = suitableFor
        self.level = level
    }
}
