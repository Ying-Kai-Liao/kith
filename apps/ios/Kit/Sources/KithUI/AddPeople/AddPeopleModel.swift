import KithKit
import Foundation
import Observation

/// What Add people asks of the cloud; `CloudClient` answers it, a fake does in tests and in the demo shots.
public protocol PeopleCodesCloud: Sendable {
    func myCode() async throws -> MyCode
    func resetMyCode() async throws -> MyCode
    func lookupCode(_ code: String) async throws -> CodeOwner
    func addContact(code: String, via: ContactAddVia) async throws -> Contact
}

extension CloudClient: PeopleCodesCloud {}

/// The Add people sheet (people-share design 2.3): this account's code to show or share, and what happens when a code is
/// opened. A scan adds at once (showing a code is the yes); a link asks first, since a link can be forwarded.
@MainActor
@Observable
public final class AddPeopleModel: Identifiable {
    public enum Tab: Hashable, Sendable { case scan, code }

    /// Who a code belongs to: the face and name, nothing else (never an address).
    public struct Person: Equatable, Sendable {
        public var userId: String
        public var name: String?
        public var display: String { name.flatMap { $0.trimmingCharacters(in: .whitespaces).isEmpty ? nil : $0 } ?? PersonChatNames.placeholder }
    }

    public enum Phase: Equatable {
        case idle
        case working
        /// A link was opened: Add <name> or Cancel.
        case confirm(Person)
        /// The contact is made. `contactId` opens its chat.
        case added(Person, contactId: String)
        /// One neutral line.
        case line(String)
    }

    /// One line for every code that can't be used (unknown, reset, removed pair): the cloud's one 404 tells them apart no better.
    public static let notFoundLine = "That code doesn't work. Ask for a new one."
    public static let notKithLine = "That isn't a Kith code."
    public static let ownCodeLine = "That's your own code."
    public static let failedLine = "Couldn't add. Check your connection and try again."

    public let id = UUID()
    public var tab: Tab
    public private(set) var phase: Phase = .idle
    /// How the person was added (set with `.added`): a link goes straight to the chat, a scan stays on the card.
    public private(set) var addedVia: ContactAddVia = .scan
    public private(set) var mine: MyCode?
    public private(set) var mineFailed = false
    public private(set) var resetting = false
    public private(set) var resetFailed = false
    /// This account's own name for the card (as the sign-in has it); nil shows no name rather than an address.
    public let myName: String?
    public let myUserId: String?

    let cloud: any PeopleCodesCloud
    let chats: PersonChatStore?
    /// Opens the chat of a contact (the app's selection).
    let openChat: @MainActor (String) -> Void
    private var pending: (code: String, via: ContactAddVia)?
    /// The account's store, where the last known code is kept so it shows at once.
    private let store: SharedStore.Context?
    private var refreshed = false

    public init(cloud: any PeopleCodesCloud, myUserId: String?, myName: String?, chats: PersonChatStore?, tab: Tab = .scan,
                store: SharedStore.Context? = nil, openChat: @escaping @MainActor (String) -> Void) {
        self.store = store
        self.mine = store?.myCode
        self.cloud = cloud
        self.myUserId = myUserId
        self.myName = myName
        self.chats = chats
        self.tab = tab
        self.openChat = openChat
    }

    // MARK: my code

    public func loadMine() async {
        // A cached code shows at once; the cloud is still asked once, since a reset on another device changes it.
        guard !refreshed else { return }
        refreshed = true
        do {
            let code = try await cloud.myCode()
            if code != mine { mine = code }
            store?.myCode = code
            mineFailed = false
        } catch {
            refreshed = false
            mineFailed = mine == nil
        }
    }

    /// Reset my code: the old code and link stop working, contacts already made stay. A second tap while one runs does nothing.
    public func reset() async {
        guard !resetting else { return }
        resetting = true
        defer { resetting = false }
        do {
            let code = try await cloud.resetMyCode()
            mine = code
            store?.myCode = code
            resetFailed = false
        } catch {
            resetFailed = true
        }
    }

    // MARK: opening a code

    /// A code from a scan, a link or the pasteboard. Nothing happens while another one is being worked on or waits for its yes.
    public func open(code: String, via: ContactAddVia) async {
        switch phase {
        case .working: return
        case .confirm where pending?.code == code: return
        default: break
        }
        guard ContactLink.isCode(code) else { return phase = .line(Self.notFoundLine) }
        if mine == nil { await loadMine() }
        if code == mine?.code { return phase = .line(Self.ownCodeLine) }
        phase = .working
        do {
            let owner = try await cloud.lookupCode(code)
            if owner.userId == myUserId { return phase = .line(Self.ownCodeLine) }
            let person = Person(userId: owner.userId, name: owner.name)
            switch via {
            case .scan:
                await add(person, code: code, via: .scan)
            case .link:
                pending = (code, .link)
                phase = .confirm(person)
            }
        } catch {
            phase = .line(Self.line(for: error))
        }
    }

    /// The text of a QR the camera read: a Kith code adds at once, anything else is one neutral line.
    public func scanned(_ text: String) async {
        if phase == .working { return }
        guard let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
              let code = ContactLink.code(in: url, scheme: AppEnvironment.current.urlScheme) else { return phase = .line(Self.notKithLine) }
        await open(code: code, via: .scan)
    }

    /// Add <name> on the confirm card. A second tap while it runs does nothing.
    public func confirm() async {
        guard case .confirm(let person) = phase, let pending else { return }
        self.pending = nil
        await add(person, code: pending.code, via: pending.via)
    }

    /// Cancel on the confirm card, or Done on the found card: back to the sheet.
    public func dismissResult() {
        pending = nil
        if phase != .working { phase = .idle }
    }

    /// Message on the found card, and the link's landing: the new contact's chat.
    public func openAddedChat() {
        if case .added(_, let contactId) = phase { openChat(contactId) }
    }

    private func add(_ person: Person, code: String, via: ContactAddVia) async {
        phase = .working
        // Epoch is never sent: a pair someone removed stays removed until the Mac's fresh-start rule ships.
        do {
            // A pair that was already live: the same contact comes back, and the other side hears nothing a second time.
            let wasLive = chats?.contacts.contains { $0.other.userId == person.userId && $0.live } ?? false
            let contact = try await cloud.addContact(code: code, via: via)
            addedVia = via
            await chats?.loadContacts()
            if !wasLive { chats?.noteAddedByMe(contact, via: via) }
            phase = .added(person, contactId: contact.contactId)
            if !wasLive { await chats?.announceAdded(contact, via: via, myName: myName) }
        } catch {
            phase = .line(Self.line(for: error))
        }
    }

    static func line(for error: Error) -> String {
        guard let error = error as? CloudError else { return failedLine }
        if error.status == 404 { return notFoundLine }
        if error.cloudCode == .rateLimited { return error.errorDescription ?? failedLine }
        return failedLine
    }
}
