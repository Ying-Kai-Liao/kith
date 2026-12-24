import Foundation

/// The words of an agent's Websites section and its "Add a website" sheet, and the reading of what was typed there.
/// The reading only picks the button's label and the plain-address error: the host decides what it accepts.
public enum Websites {
    public static let title = "Websites"
    public static let addRow = "Add a website"
    public static let addedByYou = "Added by you"
    public static func comesWith(_ agent: String) -> String { "Comes with \(agent)" }
    public static func empty(_ agent: String) -> String {
        "None yet. When someone else's chat with \(agent) needs one, you're asked."
    }
    public static func footer(_ agent: String) -> String {
        "For everyone \(agent) is shared with, its commands can download from and upload to these without asking you. "
            + "Opening a page, even on one of them, may still ask. Changes apply from the next message." // pronoun-ok: about websites
    }
    public static let placeholder = "example.org or a link"
    public static let note = "Only this exact address. www.example.org is a separate one."
    public static let notAnAddress = "Type a plain address, like example.org."
    public static func listed(_ host: String) -> String { "\(host) is already on the list." }
    public static func couldNotAdd(_ host: String) -> String { "Couldn't add \(host). Try again." }
    public static func couldNotRemove(_ host: String) -> String { "Couldn't remove \(host). Try again." }

    /// The host in `text`, a bare address or a pasted web link, lowercased; nil when there is none.
    public static func host(in text: String) -> String? {
        let typed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !typed.isEmpty, !typed.contains(where: \.isWhitespace) else { return nil }
        var host = typed
        if typed.contains("://") || typed.contains(where: { "/?#".contains($0) }) {
            guard let url = URLComponents(string: typed.contains("://") ? typed : "https://" + typed),
                  ["http", "https"].contains(url.scheme?.lowercased() ?? ""), url.user == nil,
                  let found = url.host else { return nil }
            host = found
        }
        if host.hasSuffix(".") { host.removeLast() }
        let labels = host.lowercased().split(separator: ".", omittingEmptySubsequences: false)
        guard labels.count > 1, labels.allSatisfy({ label in
            !label.isEmpty && label.allSatisfy { $0.isLetter || $0.isNumber || $0 == "-" }
        }) else { return nil }
        return host.lowercased()
    }

    /// "Add", or "Add docs.example.org" once the host has been read out of a link.
    public static func addButton(_ text: String) -> String {
        let typed = text.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard let host = host(in: text), host != typed else { return "Add" }
        return "Add \(host)"
    }

    public static func isListed(_ host: String, in grants: [AccessGrant]) -> Bool {
        AccessTab.websites(grants).contains { $0.target.lowercased() == host.lowercased() }
    }
}
