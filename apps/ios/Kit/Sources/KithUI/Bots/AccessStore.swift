import KithKit
import Foundation
import Observation

/// The agent sheet's Access tab: this agent's keys, who may use it and what they spent. Owner only; a section the
/// host refuses (403) or doesn't have (404) is left out, and when none is left the tab goes.
@MainActor @Observable
final class AccessStore {
    enum Section<T> {
        case loading
        case loaded(T)
        /// 403 or 404: not shown.
        case hidden
        case failed(String)
    }

    let agent: String
    private let client: () async throws -> HostClient
    private(set) var keys: Section<[KeyRecord]> = .loading
    private(set) var ledger: Section<[AccessGrant]> = .loading
    private(set) var allowed: Section<AllowedList> = .loading
    /// The merged rules (`agentRules`); nil on a host that doesn't answer it, and the page falls back to `allowed`.
    private(set) var rules: [HostContract.AgentRule]?
    private(set) var people: AgentPeople?
    /// Whether `agentPeople` has answered or failed. Until then an empty ledger doesn't mean "only you".
    private(set) var peopleRead = false
    /// Names for the people the agent is shared with who have no ledger row to carry one.
    private(set) var hostPeople: [HostPerson] = []
    /// False once the host has answered that it can't add a website (an older host).
    private(set) var canAddSite = true
    private(set) var addingSite = false
    /// "Couldn't remove example.org. Try again.": the Websites section says it, never the host's own words.
    private(set) var siteError: String?
    /// Remove calls on their way: "key/<profile>" or "grant/<key>"; their rows are disabled.
    private(set) var removing: Set<String> = []
    private(set) var removeError: String?
    /// The allowed rule whose removal failed, so its page says which and offers Try again; cleared by the next removal.
    /// The key whose removal failed, for the same reason.
    private(set) var failedKey: KeyRecord?
    private(set) var failedRule: (id: String, label: String)?

    init(agent: String, client: @escaping () async throws -> HostClient) {
        self.agent = agent
        self.client = client
    }

    /// False once the host has refused everything: a member, or an older host.
    var available: Bool {
        if case .hidden = keys, case .hidden = ledger { return false }
        return true
    }

    var keysHidden: Bool {
        if case .hidden = keys { return true }
        return false
    }

    var held: [KeyRecord] {
        if case .loaded(let all) = keys { return AccessTab.keys(all, for: agent) }
        return []
    }

    func load() async {
        #if DEBUG
        if DemoAccess.active(agent) {
            keys = .loaded(DemoAccess.keys); ledger = .loaded(DemoAccess.grants); people = DemoAccess.people
            hostPeople = []; peopleRead = true
            allowed = .loaded(DemoAccess.allowed); rules = DemoAccess.rules
            return
        }
        #endif
        async let k: Void = loadKeys()
        async let l: Void = loadLedger()
        async let a: Void = loadAllowed()
        async let r: Void = loadRules()
        _ = await (k, l, a, r)
    }

    private func loadRules() async {
        if let answer = try? await client().agentRules(agent: agent) { rules = answer.rules }
    }

    private func loadAllowed() async {
        do {
            allowed = .loaded(try await client().allowedRules(agent: agent))
        } catch where AccessTab.isUnavailable(error) {
            allowed = .hidden
        } catch {
            if case .loaded = allowed {} else { allowed = .failed(error.localizedDescription) }
        }
    }

    func remove(_ rule: AllowedRule) async { await remove(ruleId: rule.id, label: rule.text()) }

    func remove(ruleId: String, label: String? = nil) async {
        let token = "allowed/" + ruleId
        guard removing.insert(token).inserted else { return }
        removeError = nil
        failedRule = nil
        defer { removing.remove(token) }
        do {
            try await client().removeAllowedRule(agent: agent, id: ruleId)
        } catch where AccessTab.isNotFound(error) {
            // A second tap, or already gone: the refreshed list is what is true now.
        } catch {
            removeError = error.localizedDescription
            failedRule = (ruleId, label ?? ruleId)
        }
        await loadAllowed()
        await loadRules()
    }

    private func loadKeys() async {
        do {
            keys = .loaded(try await client().listKeys())
        } catch where AccessTab.isUnavailable(error) {
            keys = .hidden
        } catch {
            if case .loaded = keys {} else { keys = .failed(error.localizedDescription) }
        }
    }

    private func loadLedger() async {
        do {
            let c = try await client()
            ledger = .loaded(try await c.accessLedger(agent: agent).grants)
            // A failure keeps what was read before; without it a person shows no budget line.
            if let answer = try? await c.agentPeople(agent) {
                let named = Set(persons(with: answer).filter { $0.name != $0.id }.map(\.id))
                if !AccessTab.shared(answer).allSatisfy(named.contains), let all = try? await c.people() { hostPeople = all }
                people = answer
            }
            peopleRead = true
        } catch where AccessTab.isUnavailable(error) {
            ledger = .hidden
        } catch {
            if case .loaded = ledger {} else { ledger = .failed(error.localizedDescription) }
        }
    }

    // MARK: people and websites

    private func persons(with people: AgentPeople?) -> [AccessTab.Person] {
        guard case .loaded(let grants) = ledger else { return [] }
        return AccessTab.people(grants, shared: AccessTab.shared(people)) { id in
            hostPeople.first { $0.personId == id }?.name
        }
    }

    /// The People section and card; nil while it isn't known whether anyone has the agent.
    var persons: [AccessTab.Person]? {
        guard case .loaded = ledger else { return nil }
        let list = persons(with: people)
        return list.isEmpty && !peopleRead ? nil : list
    }

    /// Adds a website for everyone the agent is shared with. Returns nil when the sheet is done with (added, or this
    /// host can't add, which hides the row), else what the sheet says. A second call while one is on its way does
    /// nothing.
    func addSite(_ host: String) async -> String? {
        guard !addingSite else { return nil }
        addingSite = true
        siteError = nil
        defer { addingSite = false }
        #if DEBUG
        if DemoAccess.active(agent) {
            show(AccessGrant(key: "domain:\(agent):*:\(host)", kind: "domain", agent: agent, person: "*", target: host, approvedBy: "owner"))
            return nil
        }
        #endif
        do {
            let answer = try await client().addGuestSite(agent: agent, host: host)
            if let row = answer.added { show(row) }
        } catch where AccessTab.isUnavailable(error) {
            canAddSite = false
            return nil
        } catch {
            return Websites.couldNotAdd(host)
        }
        // The row is already up; the reread only brings it in line with the host, so the sheet doesn't wait for it.
        Task { await loadLedger() }
        return nil
    }

    private func show(_ row: AccessGrant) {
        guard case .loaded(let grants) = ledger else { return }
        ledger = .loaded(grants.filter { $0.key != row.key } + [row])
    }

    func revoke(_ key: KeyRecord) async {
        let token = "key/" + key.profile
        guard removing.insert(token).inserted else { return }
        removeError = nil
        failedKey = nil
        defer { removing.remove(token) }
        do {
            try await client().revokeKey(agent: agent, service: key.service, profile: key.profile)
            await loadKeys()
        } catch {
            removeError = error.localizedDescription
            failedKey = key
        }
    }

    /// Saved keys this agent doesn't hold yet: what "Give it a key" offers.
    var giveable: [KeyRecord] {
        guard case .loaded(let all) = keys else { return [] }
        let mine = Set(held.map(\.profile))
        return all.filter { !mine.contains($0.profile) }
    }

    /// "Not given: ..." for the Keys page; cleared when a grant starts.
    private(set) var giveError: String?

    func clearGiveError() { giveError = nil }

    /// Gives this agent a saved key, then reloads so the list and the Access tab are fresh. Returns whether it worked.
    func give(_ key: KeyRecord) async -> Bool {
        let token = "give/" + key.profile
        guard removing.insert(token).inserted else { return false }
        giveError = nil
        defer { removing.remove(token) }
        #if DEBUG
        if DemoAccess.active(agent) { return true }
        #endif
        do {
            try await client().grantKey(agent: agent, service: key.service, profile: key.profile)
            await loadKeys()
            return true
        } catch {
            giveError = error.localizedDescription
            return false
        }
    }

    /// Opens a Key card for this agent in its chat. Only names go; the key is typed into the card.
    func openKeyCard(service: String, account: String) async -> Bool {
        let token = "give/new"
        guard removing.insert(token).inserted else { return false }
        giveError = nil
        defer { removing.remove(token) }
        #if DEBUG
        if DemoAccess.active(agent) { return true }
        #endif
        do {
            try await client().openKeyCard(service: service, profile: service + "/" + account, grant: agent)
            return true
        } catch {
            giveError = error.localizedDescription
            return false
        }
    }

    func remove(_ grant: AccessGrant) async {
        let token = "grant/" + grant.key
        guard removing.insert(token).inserted else { return }
        let website = AccessTab.isWebsite(grant)
        if website { siteError = nil } else { removeError = nil }
        defer { removing.remove(token) }
        #if DEBUG
        if DemoAccess.active(agent) {
            if case .loaded(let grants) = ledger { ledger = .loaded(grants.filter { $0.key != grant.key }) }
            return
        }
        #endif
        do {
            try await client().removeGrant(grant)
            await loadLedger()
        } catch where website && AccessTab.isNotFound(error) {
            await loadLedger()
        } catch {
            if website { siteError = Websites.couldNotRemove(grant.target) } else { removeError = error.localizedDescription }
        }
    }
}

#if DEBUG
/// The `-kithDemoScreens agent-access` shot: a fixed keys list and ledger for the demo bot.
enum DemoAccess {
    static func active(_ agent: String) -> Bool { DemoScreens.active && agent == "coder" }
    static let keys = [
        KeyRecord(profile: "github/work", service: "github", account: "work", vars: ["GITHUB_TOKEN"], agents: ["coder"],
                  lastUsed: ISO8601DateFormatter().string(from: .now.addingTimeInterval(-3 * 3600))),
        KeyRecord(profile: "notion/sam", service: "notion", account: "sam", vars: ["NOTION_TOKEN"], agents: ["coder", "designer"], lastUsed: nil),
        // Saved but not this agent's: what "Give it a key" offers.
        KeyRecord(profile: "github/home", service: "github", account: "home", vars: ["GITHUB_TOKEN"], agents: ["designer"], lastUsed: nil),
        KeyRecord(profile: "stripe/shop", service: "stripe", account: "shop", vars: ["STRIPE_KEY"], agents: [], lastUsed: nil),
    ]
    static let grants = [
        AccessGrant(key: "g1", kind: "read", agent: "coder", person: "sam", name: "Sam", target: "~/docs", since: 1_760_000_000_000),
        AccessGrant(key: "g2", kind: "domain", agent: "coder", person: "sam", name: "Sam", target: "pypi.org"),
        AccessGrant(key: "g3", kind: "write", agent: "coder", person: "jo", name: "Jo", target: "~/notes"),
        AccessGrant(key: "g4", kind: "domain", agent: "coder", person: "*", target: "registry.example.com", approvedBy: "package"),
        AccessGrant(key: "g5", kind: "domain", agent: "coder", person: "*", target: "docs.example.org", approvedBy: "owner"),
    ]
    static let allowed = AllowedList(allowed: [
        AllowedRule(id: "a1b2c3d4", rule: "Bash(ls /tmp)", reason: "[Data Exfiltration]",
                    added: ISO8601DateFormatter().string(from: .now.addingTimeInterval(-2 * 3600))),
    ])
    /// Both sources: the package's allow / ask / deny, and one rule "Always allow" remembered (the only removable one).
    static let rules: [HostContract.AgentRule] = [
        .init(list: "allow", rule: "Read(~/projects/**)", source: "role/settings.json"),
        .init(list: "allow", rule: "Bash(git status:*)", source: "role/settings.json"),
        .init(list: "allow", rule: "Bash(ls /tmp)", source: "allowed.json", id: "a1b2c3d4", kind: "bash"),
        .init(list: "ask", rule: "Bash(git push:*)", source: "role/settings.json"),
        .init(list: "deny", rule: "Read(~/.ssh/**)", source: "role/settings.json"),
        .init(list: "deny", rule: "Bash(rm -rf:*)", source: "role/settings.json"),
    ]
    static let people = try? JSONDecoder().decode(AgentPeople.self, from: Data(
        #"{"agent":"coder","month":"2026-10","people":{"sam":4.2,"jo":0.8},"budgets":{"sam":20,"jo":null}}"#.utf8))
}
#endif
