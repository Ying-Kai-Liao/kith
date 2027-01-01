import CryptoKit
import Foundation

/// Values shared between the app, its widgets and its notification extension through the App Group,
/// one namespace per account context so a signed-out account's data never shows in another.
public enum SharedStore {
    public static let appGroup = AppEnvironment.current.appGroup
    /// The APNs push relay (serve/relay in this repo): the build's `KITH_PUSH_RELAY_HOST`, else `defaultRelayURL`.
    public static let relayURL = relayURL(host: Bundle.main.object(forInfoDictionaryKey: "KithPushRelayHost") as? String)

    /// Used when the build names no relay host.
    static let defaultRelayURL = "https://kith-relay.lykevin890919.workers.dev"

    static func relayURL(host: String?) -> String {
        guard let host = host?.trimmingCharacters(in: .whitespaces), !host.isEmpty, !host.hasPrefix("$(") else { return defaultRelayURL }
        return "https://\(host)"
    }

    private static var defaults: UserDefaults { UserDefaults(suiteName: appGroup) ?? .standard }

    /// Widgets read only the account selected by the app. Stores capture a fixed
    /// context so late responses from a previous account cannot write into it.
    public static var activeAccountID: String? {
        get { defaults.string(forKey: "activeAccountID") }
        set { defaults.set(newValue, forKey: "activeAccountID") }
    }

    public static var activeContext: Context { Context(accountID: activeAccountID) }

    public struct Context: Sendable {
        /// The raw Clerk user ID; nil = the local (signed-out) context.
        public let accountID: String?
        /// The UserDefaults suite (the App Group; tests use their own).
        private let suite: String
        private var defaults: UserDefaults { UserDefaults(suiteName: suite) ?? .standard }
        public var id: String { accountID.map { Self.digest($0) } ?? "local" }

        public init(accountID: String?, suite: String = SharedStore.appGroup) {
            self.accountID = accountID
            self.suite = suite
        }

        private static let names = ["computers", "bots", "usage", "lastComputerId", "composerDrafts", "computerOrder",
                                    "pendingShares", "lastShareTarget", "personNames", "myCode", "memberLeave"]
        private func key(_ name: String) -> String { accountID == nil ? name : "account.\(id).\(name)" }
        public static func digest(_ value: String) -> String {
            SHA256.hash(data: Data(value.utf8)).map { String(format: "%02x", $0) }.joined()
        }
        private func read<T: Decodable>(_ type: T.Type, _ name: String) -> T? {
            defaults.data(forKey: key(name)).flatMap { try? JSONDecoder().decode(type, from: $0) }
        }
        private func write<T: Encodable>(_ value: T?, _ name: String) {
            defaults.set(value.flatMap { try? JSONEncoder().encode($0) }, forKey: key(name))
        }

        /// Computers this context may reach (no secrets: pinned public keys and addresses).
        public var computers: [Computer] {
            get { read([Computer].self, "computers") ?? [] }
            nonmutating set { write(newValue, "computers") }
        }
        /// Device-local ordering, isolated by account.
        public var computerOrder: ComputerOrder? {
            get { read(ComputerOrder.self, "computerOrder") }
            nonmutating set { write(newValue, "computerOrder") }
        }
        /// The widgets' snapshot of every computer's bots.
        public var bots: [BotSnapshot] {
            get { read([BotSnapshot].self, "bots") ?? [] }
            nonmutating set { write(newValue, "bots") }
        }
        public var usage: [ComputerID: Usage] {
            get { read([ComputerID: Usage].self, "usage") ?? [:] }
            nonmutating set { write(newValue, "usage") }
        }
        /// Unsent text, isolated by account, computer, bot and thread; not a transcript cache.
        public var composerDrafts: [ComputerID: [String: String]] {
            get { read([ComputerID: [String: String]].self, "composerDrafts") ?? [:] }
            nonmutating set { write(newValue, "composerDrafts") }
        }

        /// Links shared from other apps (the share extension) that the app has yet to send.
        public var pendingShares: [PendingShare] {
            get { read([PendingShare].self, "pendingShares") ?? [] }
            nonmutating set { write(newValue.isEmpty ? nil : newValue, "pendingShares") }
        }
        /// The chat the last share went to; the share sheet starts there.
        public var lastShareTarget: BotReference? {
            get { read(BotReference.self, "lastShareTarget") }
            nonmutating set { write(newValue, "lastShareTarget") }
        }

        /// Who each person chat is with, by contact id: what a person-chat notification calls its sender. Names only.
        public var personNames: [String: String] {
            get { read([String: String].self, "personNames") ?? [:] }
            nonmutating set { write(newValue.isEmpty ? nil : newValue, "personNames") }
        }

        /// Whether each computer's last Hello said it forgets a member who left (`Hello.memberLeave`), kept so Leave still
        /// shows while the Mac sleeps. A computer never heard from has no entry: Leave stays hidden.
        public var memberLeave: [ComputerID: Bool] {
            get { read([ComputerID: Bool].self, "memberLeave") ?? [:] }
            nonmutating set { write(newValue.isEmpty ? nil : newValue, "memberLeave") }
        }

        /// This account's contact code and link, kept so the QR draws before the cloud answers. Not a secret; erased with the account.
        public var myCode: MyCode? {
            get { read(MyCode.self, "myCode") }
            nonmutating set { write(newValue, "myCode") }
        }

        /// This person skipped "What's your name?" on this device. Not one of `names`: signing out keeps it, so signing back
        /// in does not ask again.
        public var nameAskSkipped: Bool {
            get { defaults.bool(forKey: key("nameAskSkipped")) }
            nonmutating set { defaults.set(newValue, forKey: key("nameAskSkipped")) }
        }

        /// This person was told on this device that groups see their photo (`PhotoNotice`, or a name step that said
        /// "name and photo" and was saved). Kept through sign-out, like `nameAskSkipped`.
        public var photoTold: Bool {
            get { defaults.bool(forKey: key("photoTold")) }
            nonmutating set { defaults.set(newValue, forKey: key("photoTold")) }
        }

        /// The most recently active computer; the Usage widget shows only this one.
        public var lastComputerId: ComputerID? {
            get { defaults.string(forKey: key("lastComputerId")) }
            nonmutating set { defaults.set(newValue, forKey: key("lastComputerId")) }
        }

        /// Deep links carry the context they were made in, so an old widget or activity
        /// can't open another account's bot: `kith://bot/<botId>?scope=<id>&computer=<computerId>`.
        public func botURL(_ ref: BotReference) -> URL {
            var url = URLComponents()
            url.scheme = AppEnvironment.current.urlScheme
            url.host = "bot"
            url.path = "/" + ref.botId
            url.queryItems = [
                URLQueryItem(name: "scope", value: id),
                URLQueryItem(name: "computer", value: ref.computerId),
            ]
            return url.url ?? AppEnvironment.current.link("bot")
        }

        /// The bot a deep link points at, or nil when it belongs to another context or is malformed.
        public func reference(from link: URL) -> BotReference? {
            let url = link
            guard let scheme = url.scheme, AppEnvironment.current.accepts(scheme: scheme), url.host() == "bot",
                  let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
                  items.first(where: { $0.name == "scope" })?.value == id,
                  let computer = items.first(where: { $0.name == "computer" })?.value,
                  RelayCrypto.computerIdRaw(computer) != nil else { return nil }
            let botId = String(url.path(percentEncoded: false).dropFirst())
            guard !botId.isEmpty, !botId.contains("/") else { return nil }
            return BotReference(accountId: accountID, computerId: computer, botId: botId)
        }

        /// Signing out or removing the account: device keys, computers, widget snapshot and caches go.
        public func erase() {
            // First: it waits out the writes already queued, a mirror save among them.
            UnsentFiles.erase(self)
            // Invite tokens go with the computers they were kept for.
            let tokens = KeychainInviteStore(context: self)
            for computer in computers { tokens.forget(computer.id) }
            for share in pendingShares { ShareFiles.appGroup.remove(shareId: share.id) }
            for name in Self.names { defaults.removeObject(forKey: key(name)) }
            DeviceIdentity.delete(context: self)
            let caches = URL.cachesDirectory
            let marker = "-\(id)-"
            for file in (try? FileManager.default.contentsOfDirectory(atPath: caches.path())) ?? []
            where file.hasPrefix("kith-mirror-") && file.contains(marker) {
                try? FileManager.default.removeItem(at: caches.appending(path: file))
            }
        }
    }
}

public extension SharedStore.Context {
    /// Every usage provider this account's computers have reported, plus Claude and Codex so
    /// there's a choice before the first report. Sorted by name.
    var usageProviders: [(id: String, name: String)] {
        var names = ["claude": "Claude", "codex": "Codex"]
        for report in usage.values { for provider in report.providers { names[provider.id] = provider.name } }
        return names.map { (id: $0.key, name: $0.value) }.sorted { $0.name < $1.name }
    }
}
