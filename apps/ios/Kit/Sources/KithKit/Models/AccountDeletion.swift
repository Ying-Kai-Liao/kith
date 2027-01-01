import Foundation

// Delete account: what the question says and what an answer means. The words are designer's (2026-12-31); the Mac app has
// the same ones in shared/delete-account.ts.

/// Someone who linked a chat app (telegram, discord, slack) on one of the account's computers.
public struct LinkedPerson: Equatable, Sendable {
    public var name: String
    public var chats: [String]

    public init(name: String, chats: [String]) {
        self.name = name
        self.chats = chats
    }
}

public struct DeleteQuestion: Equatable, Sendable {
    public struct Face: Equatable, Sendable, Identifiable {
        public var id: String
        public var name: String
    }
    /// Who loses access. Said without names when they aren't known, never left out for an owner.
    public struct Loses: Equatable, Sendable {
        public var text: String
        public var faces: [Face]
    }

    public var goes: [String]
    public var loses: Loses?
    public var stays: [String]

    /// `preview` nil: the names couldn't be loaded, so `macs` and `shared` are what the app knows by itself. `allChats`
    /// false: a computer couldn't say who linked a chat app.
    public init(preview: DeletePreview?, macs known: [String], shared: Bool, linked: [LinkedPerson], allChats: Bool) {
        let macs = preview?.macs ?? known
        var goes = ["Your name, email and photo, and your chats with people."]
        let sharers = preview?.sharers ?? []
        if preview == nil ? shared : !sharers.isEmpty {
            let names = sharers.compactMap(\.name)
            goes.append(
                names.count == sharers.count && (1...2).contains(names.count)
                    ? "Your access to \(Self.and(names.map { "\($0)’s" })) agents and groups."
                    : "Your access to agents and groups shared with you.")
        }
        if !macs.isEmpty { goes.append("Reaching \(Self.macNames(macs)) from your phone and the web.") }

        let everyone = Loses(text: "Everyone you invited loses access to your agents and groups in Kith.", faces: [])
        var loses: Loses?
        if let preview {
            let all = preview.people.map { (id: $0.userId, name: $0.name) } + preview.bots.map { (id: "bot:\($0)", name: Optional($0)) }
            let named = all.compactMap { person in person.name.map { Face(id: person.id, name: $0) } }
            if !all.isEmpty, named.count < all.count {
                loses = everyone
            } else if !all.isEmpty {
                let verb = all.count == 1 ? "loses" : "lose"
                loses = Loses(text: "\(Self.some(named.map(\.name), shown: 3)) \(verb) access to your agents and groups in Kith.",
                              faces: Array(named.prefix(3)))
            }
        } else if !macs.isEmpty {
            loses = everyone
        }

        var stays: [String] = []
        if !macs.isEmpty { stays.append("Your agents, their chats and your files, on \(Self.macNames(macs)).") } // pronoun-ok: agents' chats
        let inChats = linked.filter { !$0.chats.isEmpty }
        if !macs.isEmpty, !allChats {
            stays.append("Anyone who linked Telegram, Discord or Slack can still use your agents there.")
        } else if !inChats.isEmpty {
            let apps = [("telegram", "Telegram"), ("discord", "Discord"), ("slack", "Slack")]
                .filter { app in inChats.contains { $0.chats.contains(app.0) } }
                .map(\.1)
            stays.append("\(Self.some(inChats.map(\.name), shown: 2)) can still use your agents in \(Self.and(apps)).")
        }
        stays.append("Messages you sent, for the people who got them.") // pronoun-ok: the messages

        self.goes = goes
        self.loses = loses
        self.stays = stays
    }

    static func and(_ names: [String]) -> String {
        guard let last = names.last, names.count > 1 else { return names.first ?? "" }
        return "\(names.dropLast().joined(separator: ", ")) and \(last)"
    }

    private static func some(_ names: [String], shown: Int) -> String {
        names.count <= shown ? and(names) : "\(names.prefix(2).joined(separator: ", ")) and \(names.count - 2) more"
    }

    static func macNames(_ macs: [String]) -> String { macs.count > 2 ? "your \(macs.count) Macs" : and(macs) }
}

/// The request certainly never left this phone.
public struct DeleteNotSent: Error {
    public let underlying: any Error

    public init(_ underlying: any Error) { self.underlying = underlying }
}

public enum DeleteOutcome: Equatable, Sendable {
    case deleted(appleLeft: Bool)
    case failed(offline: Bool)
    case unsure

    /// The cloud's own refusals, all from before the login goes. Any other error answer (a proxy's, a crash) proves nothing.
    private static let refused: Set<CloudErrorCode> = [.badRequest, .unauthenticated, .forbidden, .notFound, .rateLimited, .internal]

    private static let neverConnected: Set<URLError.Code> = [
        .notConnectedToInternet, .cannotFindHost, .cannotConnectToHost, .dnsLookupFailed, .dataNotAllowed, .internationalRoamingOff,
    ]

    /// What the answer to a delete means. "Failed" promises the account still works, so it is said only when the request
    /// never left or the cloud itself refused it, and never again after a try whose answer was lost: that one may have landed.
    public static func of(_ result: Result<AccountDeleted, any Error>, unsureBefore: Bool) -> DeleteOutcome {
        switch result {
        case .success(let answer):
            return .deleted(appleLeft: answer.appleLeft == true)
        case .failure(let error):
            let cloud = error as? CloudError
            if cloud?.cloudCode == .accountDeleted { return .deleted(appleLeft: false) }
            if unsureBefore { return .unsure }
            if let notSent = error as? DeleteNotSent { return .failed(offline: notSent.underlying is URLError) }
            if let cloud { return refused.contains(cloud.cloudCode) ? .failed(offline: false) : .unsure }
            if let url = error as? URLError, neverConnected.contains(url.code) { return .failed(offline: true) }
            return .unsure
        }
    }

    /// What the card says after a try. `left` is the account this phone uses now, when a second one took over.
    public func words(macs: [String], left: String?) -> String {
        switch self {
        case .unsure:
            return "No answer from Kith. Your account may already be deleted. Try again to make sure."
        case .failed(let offline):
            return "Couldn’t delete your account. \(offline ? "No connection." : "Kith had a problem.") Nothing was deleted, and your account still works."
        case .deleted(let appleLeft):
            var out = ["Your account is deleted."]
            if !macs.isEmpty { out.append("Your agents and chats are still on \(DeleteQuestion.macNames(macs)).") }
            if let left {
                out.append("You’re now using \(left).")
            } else if macs.isEmpty {
                out.append("You’re signed out on all your devices.")
            }
            if appleLeft { out.append("To finish, open Settings on your iPhone, your name, Sign in with Apple, and remove Kith.") }
            return out.joined(separator: " ")
        }
    }
}
