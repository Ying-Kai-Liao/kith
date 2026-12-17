import Foundation
import os
import KithKit

private let log = Logger(subsystem: Bundle.main.bundleIdentifier ?? "Kith", category: "ShareHost")

/// What looking for the computer that takes a share found. `missing` carries the row's reason code: nil while no owned
/// computer is on (the Mac really is off), "connecting", "noAnswer" (a call to a Mac failed) or "notOnMac" (every Mac
/// answered and none lists this contact).
public enum ShareHostOutcome {
    case found(any PersonChatHost)
    case missing(reason: String?)
}

/// An owned computer that is online or connecting, and how to ask it which chats it keeps.
public struct ShareHostCandidate {
    public let host: any PersonChatHost
    public let connecting: Bool
    public let contactIds: () async throws -> [String]

    public init(host: any PersonChatHost, connecting: Bool, contactIds: @escaping () async throws -> [String]) {
        (self.host, self.connecting, self.contactIds) = (host, connecting, contactIds)
    }
}

@MainActor
public enum ShareHostLookup {
    /// `candidates` are only the owner's own computers (never a guest's, a bot's or a shared one): a share is owner-only on
    /// the Mac. With one, the share goes straight to it, since the Mac itself refuses a contact it doesn't list; with
    /// several, the chat lists pick the one that has the contact, and a failed list is told apart from a list without it.
    public static func resolve(_ candidates: [ShareHostCandidate], contactId: String) async -> ShareHostOutcome {
        if candidates.isEmpty { return .missing(reason: nil) }
        if candidates.count == 1 { return .found(candidates[0].host) }
        var failed = false
        for candidate in candidates {
            do {
                if try await candidate.contactIds().contains(contactId) { return .found(candidate.host) }
            } catch {
                failed = true
                log.error("personChats failed while looking for a share host: \(String(describing: error), privacy: .public)")
            }
        }
        if failed { return .missing(reason: "noAnswer") }
        if candidates.contains(where: \.connecting) { return .missing(reason: "connecting") }
        return .missing(reason: "notOnMac")
    }
}
