import AuthenticationServices
import Foundation
import KithKit
import Observation
import SwiftUI

/// You › Keys and accounts: the owner's saved keys on one computer, kith-auth keys grouped by service plus one row
/// per installed connector that has keys or a sign-in (OAuth), with who holds each. Only names, agents and dates ever
/// arrive here; there is no value to show.
@MainActor
@Observable
public final class KeysStore {
    public private(set) var keys: [KeyRecord] = []
    public private(set) var loaded = false
    public var error: String?
    /// A read is on its way; a second Retry while it runs does nothing.
    public private(set) var loading = false
    /// How long the key list may take before the page says it can't reach the computer.
    var listTimeout: Duration = .seconds(15)
    /// "<profile>/<agent>" pairs whose removal is on its way.
    public private(set) var removing: Set<String> = []
    /// `kithConnectorsAvailable`: which agents hold each connector. Nil until read; a failed read keeps the last one.
    public internal(set) var available: [KithAvailableConnector]?
    /// Whether 1Password is connected; nil until read.
    public internal(set) var onePassword: Bool?
    /// The Claude and Codex accounts agents run on (the host's `accounts` method); nil until read or on a host without it.
    public internal(set) var modelAccounts: [HarnessAccount]?
    /// Whether a turn may move to the other harness when its account is full (the host's `accounts` method); nil until read.
    public internal(set) var crossHarness: Bool?
    /// The Composio key's state (held by Kith itself); nil until read.
    public internal(set) var composio: ComposioStatus?
    /// Connector changes on their way ("<id>/<agent>" for a disconnect, "<id>:<key>" for a delete), so a double tap does nothing.
    public private(set) var busy: Set<String> = []
    public var changeError: String?
    /// The connector whose sign-in is open; a second tap while it runs does nothing.
    public private(set) var signingIn: String?
    let store: BotStore

    public init(store: BotStore) { self.store = store }

    public var groups: [(service: String, keys: [KeyRecord])] { KeyRecord.grouped(keys) }

    /// Installed connectors that have keys or a sign-in: a keyed one, a signed-out one, or a signed-in one even with
    /// no keys (OAuth). A Composio app is none of these: Composio's own key is the one row for them all. A keyless
    /// connector whose auth is "none" or unknown has nothing to show. Signed out first (it needs you), then by name;
    /// on a name tie the signed-in (OAuth) row sits above the key row.
    public var connectorRows: [InstalledConnector] {
        store.installedConnectors
            .filter { $0.kind != "composio" && (!$0.keyList.isEmpty || $0.auth == "signedIn" || $0.needsSignIn) }
            .sorted { a, b in
                if a.needsSignIn != b.needsSignIn { return a.needsSignIn }
                let order = a.name.localizedCaseInsensitiveCompare(b.name)
                if order != .orderedSame { return order == .orderedAscending }
                if a.isOAuth != b.isOAuth { return a.isOAuth }
                return a.id < b.id
            }
    }

    /// One key held in the Keychain, by name only: a kith-auth key (its service and account) or a connector's own key.
    public struct KeychainEntry: Identifiable {
        public let id: String
        public let title: String
        public let subtitle: String
        public let route: KeysRoute
    }

    /// Every key the Keychain holds, in the order Services lists them. A key that comes from 1Password counts there,
    /// not here, and Composio's key lives in the host's own store, not the keystore, so it is not one.
    public var keychainEntries: [KeychainEntry] {
        var rows: [KeychainEntry] = []
        for c in connectorRows {
            for k in c.keyList where k.set && !k.op {
                rows.append(KeychainEntry(id: c.id + ":" + k.name, title: c.name, subtitle: Self.keyLabel(k.name, connector: c.name), route: .connector(c.id)))
            }
        }
        for group in groups {
            for k in group.keys {
                rows.append(KeychainEntry(id: k.profile, title: Self.serviceName(group.service), subtitle: k.account, route: .service(group.service)))
            }
        }
        return rows
    }

    /// A key's variable name as plain words: "NOTION_TOKEN" on Notion reads "Token".
    static func keyLabel(_ name: String, connector: String) -> String {
        var words = name.lowercased().split(separator: "_").map(String.init)
        if words.count > 1, words.first == connector.lowercased() { words.removeFirst() }
        let text = words.joined(separator: " ")
        return text.prefix(1).uppercased() + text.dropFirst()
    }

    public func connector(_ id: String) -> InstalledConnector? { store.installedConnectors.first { $0.id == id } }

    /// The names the owner knows the agents by; a kith name with no bot here shows as it is.
    public func displayName(_ agent: String) -> String {
        store.bots.values.first { $0.hqAgent == agent }?.name ?? agent
    }

    /// The agents that hold the connector, by display name; nil when `kithConnectorsAvailable` could not be read.
    public func holders(of connector: String) -> [String]? {
        available.map { $0.holders(of: connector).map(displayName) }
    }

    /// A service's own spelling; plain capitalising gives "Github".
    public static func serviceName(_ service: String) -> String {
        let known = ["github": "GitHub", "gitlab": "GitLab", "openai": "OpenAI", "aws": "AWS",
                     "onepassword": "1Password", "openrouter": "OpenRouter", "deepseek": "DeepSeek"]
        return known[service.lowercased()] ?? service.capitalized
    }

    /// The domain for every service Kith ships (the Mac twin is keys-rows.ts); nil for any other name.
    public static func serviceSite(_ service: String) -> String? {
        let sites = [
            "github": "github.com", "gitlab": "gitlab.com", "stripe": "stripe.com", "openai": "openai.com",
            "codex": "openai.com", "anthropic": "anthropic.com", "claude": "anthropic.com", "discord": "discord.com",
            "slack": "slack.com", "telegram": "telegram.org", "notion": "notion.so", "linear": "linear.app",
            "deepseek": "deepseek.com", "grok": "x.ai", "openrouter": "openrouter.ai",
            "onepassword": "1password.com", "1password": "1password.com",
        ]
        return sites[service.lowercased().replacingOccurrences(of: " ", with: "")]
    }

    /// A connector row's sub-line, "<how> · <who>": how it is held (Signed in, Signed out, Key, Key not set) and the
    /// agents that have it, or "Not in use". A signed-out or key-not-set row with no agents is the how alone, and so
    /// is any row while the holders are unread (`available` nil).
    public func line(for connector: InstalledConnector) -> String {
        let how: String
        if connector.needsSignIn { how = "Signed out" }
        else if connector.isOAuth { how = "Signed in" }
        else if connector.keyList.contains(where: { !$0.set && !$0.op }) { how = "Key not set" }
        else { how = "Key" }
        guard let who = holders(of: connector.id) else { return how }
        if who.isEmpty { return connector.needsSignIn || how == "Key not set" ? how : how + " · Not in use" }
        return how + " · " + who.joined(separator: ", ")
    }

    /// A kith-auth service row's sub-line: several accounts list the accounts ("Keys · library, work"); one shows
    /// who holds it ("Key · Ada", or "Key · Not in use").
    public func line(forService accounts: [KeyRecord]) -> String {
        if accounts.count > 1 { return "Keys · " + accounts.map(\.account).joined(separator: ", ") }
        let who = (accounts.first?.agents ?? []).map(displayName)
        return "Key · " + (who.isEmpty ? "Not in use" : who.joined(separator: ", "))
    }

    public func load() async {
        #if DEBUG
        if DemoScreens.active {
            if !loaded {
                // The empty and error shots show the two states a Mac with no keys can be in.
                keys = DemoScreens.name == "keys-empty" || DemoScreens.name == "keys-error" ? [] : Self.demoKeys
                if DemoScreens.name == "keys-error" { error = "It didn't answer." }
                if ConnectorsDemo.on {
                    ConnectorsDemo.seed(store)
                    available = ConnectorsDemo.available
                    onePassword = true
                    composio = ConnectorsDemo.composio
                    modelAccounts = ConnectorsDemo.modelAccounts
                    crossHarness = false
                }
            }
            loaded = true
            return
        }
        #endif
        guard !loading else { return }
        loading = true
        defer { loading = false }
        async let plugins: Void = store.refreshPlugins()
        do {
            keys = try await Self.withTimeout(listTimeout) { [store] in try await store.withLink { try await $0.listKeys() } }
            error = nil
        } catch {
            // The list from before stays; the page says why it may be old.
            self.error = error.localizedDescription
        }
        // The page is usable (or says why not) as soon as the list has answered; the rest fills in after.
        loaded = true
        if let client = try? await store.ready() {
            if let rows = try? await client.kithConnectorsAvailable() { available = rows }
            if let status = try? await client.credentialStatus() { onePassword = status.onePasswordConnected }
            if let status = try? await client.composioStatus() { composio = status }
            if let rows = try? await client.accounts() {
                modelAccounts = rows.accounts
                crossHarness = rows.crossHarness
            }
        }
        await plugins
    }

    /// Runs `op`, giving up with `KeysTimeout` when it takes longer than `limit`. The timer is injectable for tests
    /// (`sleep`), so a test can make it fire at once or never, without racing real time against main-actor work.
    static func withTimeout<T: Sendable>(
        _ limit: Duration,
        sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
        _ op: @escaping @MainActor @Sendable () async throws -> T
    ) async throws -> T {
        try await withThrowingTaskGroup(of: T.self) { group in
            group.addTask { try await op() }
            group.addTask { try await sleep(limit); throw KeysTimeout() }
            defer { group.cancelAll() }
            return try await group.next()!
        }
    }

    public func remove(agent: String, from key: KeyRecord) async {
        let token = key.profile + "/" + agent
        guard !removing.contains(token) else { return }
        removing.insert(token)
        defer { removing.remove(token) }
        #if DEBUG
        if DemoScreens.active {
            try? await Task.sleep(for: .milliseconds(300))
            keys = keys.map { k in var k = k; if k.profile == key.profile { k.agents.removeAll { $0 == agent } }; return k }
            return
        }
        #endif
        do {
            try await store.withLink { try await $0.revokeKey(agent: agent, service: key.service, profile: key.profile) }
            await load()
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Takes the connector off one agent (`kithDisconnect`); the list is read again after, never patched.
    public func disconnect(agent: String, connector: String) async {
        let token = connector + "/" + agent
        guard !busy.contains(token) else { return }
        guard let bot = store.bots.values.first(where: { $0.hqAgent == agent }) else {
            changeError = "\(displayName(agent)) isn't on this computer."
            return
        }
        busy.insert(token)
        changeError = nil
        defer { busy.remove(token) }
        #if DEBUG
        if DemoScreens.active {
            try? await Task.sleep(for: .milliseconds(300))
            available = available?.map { row in
                var row = row
                if row.name == connector { row = KithAvailableConnector(name: row.name, display: row.display, auth: row.auth, connected: row.connected.filter { $0 != agent }) }
                return row
            }
            return
        }
        #endif
        do {
            let client = try await store.ready()
            try await client.kithDisconnect(botId: bot.id, connector: connector)
            available = try await client.kithConnectorsAvailable()
        } catch {
            changeError = error.localizedDescription
        }
    }

    /// Signs in to a connector; the list is read again after, never patched.
    func signIn(_ id: String, webAuthenticationSession: WebAuthenticationSession, openURL: OpenURLAction) async {
        guard signingIn == nil else { return }
        signingIn = id
        changeError = nil
        defer { signingIn = nil }
        do {
            try await ConnectorSignInFlow(model: store, webAuthenticationSession: webAuthenticationSession, openURL: openURL).signIn(id)
            await load()
        } catch {
            changeError = error.localizedDescription
        }
    }

    /// "When it's full": let a turn move to the other harness (on), or wait for the account to reset (off).
    public func setCrossHarness(_ on: Bool) async {
        let token = "cross-harness"
        guard !busy.contains(token), crossHarness != on else { return }
        busy.insert(token)
        changeError = nil
        defer { busy.remove(token) }
        #if DEBUG
        if DemoScreens.active {
            try? await Task.sleep(for: .milliseconds(300))
            crossHarness = on
            return
        }
        #endif
        do {
            let rows = try await store.ready().accountCrossHarness(value: on ? "on" : "off")
            crossHarness = rows.crossHarness
            modelAccounts = rows.accounts
        } catch {
            changeError = error.localizedDescription
        }
    }

    /// Signs the computer out of a model account: its login is removed there and it leaves every list.
    /// True when it went, so the page can close.
    public func signOut(model account: String) async -> Bool {
        let token = "model:" + account
        guard !busy.contains(token) else { return false }
        busy.insert(token)
        changeError = nil
        defer { busy.remove(token) }
        #if DEBUG
        if DemoScreens.active {
            try? await Task.sleep(for: .milliseconds(300))
            modelAccounts = modelAccounts?.filter { $0.id != account }
            return true
        }
        #endif
        do {
            let rows = try await store.ready().accountRemove(id: account)
            modelAccounts = rows.accounts
            crossHarness = rows.crossHarness
            return true
        } catch {
            changeError = error.localizedDescription
            return false
        }
    }

    /// Signs the computer out of an OAuth connector: the registration stays, so Sign in works again. The list is read
    /// again after, never patched.
    public func signOut(_ connector: String) async {
        let token = connector + ":signout"
        guard !busy.contains(token) else { return }
        busy.insert(token)
        changeError = nil
        defer { busy.remove(token) }
        #if DEBUG
        if DemoScreens.active {
            try? await Task.sleep(for: .milliseconds(300))
            store.installedConnectors = store.installedConnectors.map { c in
                guard c.id == connector else { return c }
                var c = c
                c.auth = "signedOut"
                return c
            }
            return
        }
        #endif
        do {
            try await store.connectorSignOut(connector)
        } catch {
            changeError = error.localizedDescription
        }
    }

    /// Clears one field of a connector (`credentialUpdateConnector` with an empty value). The value was never here.
    public func clear(key: String, of connector: String) async {
        let token = connector + ":" + key
        guard !busy.contains(token) else { return }
        busy.insert(token)
        changeError = nil
        defer { busy.remove(token) }
        #if DEBUG
        if DemoScreens.active {
            try? await Task.sleep(for: .milliseconds(300))
            store.installedConnectors = store.installedConnectors.map { c in
                guard c.id == connector else { return c }
                var c = c
                c.keyStatus = c.keyList.map { $0.name == key ? ConnectorKey(name: key, set: false) : $0 }
                return c
            }
            return
        }
        #endif
        do {
            try await store.ready().updateConnectorCredentials(connector, fields: [key: ""])
            await store.refreshPlugins()
        } catch {
            changeError = error.localizedDescription
        }
    }

    #if DEBUG
    /// Obvious fakes for the `keys` demo.
    static let demoKeys: [KeyRecord] = [
        KeyRecord(profile: "github/work", service: "github", account: "work", owner: "kai", vars: ["GITHUB_TOKEN"], agents: ["coder", "designer"],
                  lastUsed: "2026-10-25T08:12:00Z"),
        KeyRecord(profile: "github/personal", service: "github", account: "personal", owner: "kai", vars: ["GITHUB_TOKEN"], agents: ["personal"],
                  lastUsed: nil),
        KeyRecord(profile: "stripe/team", service: "stripe", account: "team", owner: "kai", vars: ["STRIPE_KEY"], agents: ["designer"],
                  lastUsed: "2026-10-23T17:40:00Z"),
    ]
    #endif
}

extension InstalledConnector {
    /// A connector held by signing in, not by a key: no keys of its own, signed in or out.
    var isOAuth: Bool { keyList.isEmpty && (auth == "signedIn" || needsSignIn) }
    /// The host can forget this sign-in (`connectorSignOut`): signed in by OAuth, not a Composio app (those are disconnected).
    var canSignOut: Bool { isOAuth && !needsSignIn && kind != "composio" }
}

struct KeysTimeout: LocalizedError {
    var errorDescription: String? { "It didn't answer." }
}
