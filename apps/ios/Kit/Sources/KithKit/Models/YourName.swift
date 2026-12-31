import Foundation

/// The "Your name" row of the You page: the name on the person's own account, the one their groups show.
public struct YourName: Equatable, Sendable {
    /// Nil when the account has no name that would be shown (`PersonName.usable`).
    public let name: String?

    /// `own` is the account's name by the cloud's rule (`PersonName.account`). Nil when signed out: there is no row, and
    /// nothing asks anyone to sign in for one.
    public init?(signedIn: Bool, own: String?) {
        guard signedIn else { return nil }
        name = PersonName.usable(own)
    }

    public static let title = "Your name"
    public static let note = "Everyone in your groups sees it next to your messages."
    public static let add = "Add"
    public static let addYours = "Add your name"

    public var subtitle: String { name ?? "Shown as \u{201C}\(PersonName.nobody)\u{201D}" }
}

/// What the sheet behind that row holds while it is open.
public struct YourNameEdit: Equatable, Sendable {
    /// The account's name as last read; empty for none.
    private var saved: String
    public var draft: String
    public private(set) var saving = false
    public private(set) var failed = false

    public init(current: String?, draft: String? = nil, failed: Bool = false) {
        saved = PersonName.usable(current) ?? ""
        self.draft = draft ?? saved
        self.failed = failed
    }

    /// The name Save would send: nil while the field is blank, no name, or what the account already has, so a field
    /// nobody touched never writes over a name set on another device.
    private var sendable: String? { PersonName.usable(draft).flatMap { $0 == saved ? nil : $0 } }

    public var canSave: Bool { !saving && sendable != nil }

    /// The account was read again. An untouched field follows the new name; typed text stays.
    public mutating func read(_ current: String?) {
        let next = PersonName.usable(current) ?? ""
        if draft == saved { draft = next }
        saved = next
    }

    /// The name to send, or nil when there is nothing to do or a save is already on its way.
    public mutating func start() -> String? {
        guard !saving, let name = sendable else { return nil }
        saving = true
        failed = false
        return name
    }

    public mutating func finish(saved ok: Bool) {
        saving = false
        failed = !ok
    }
}
