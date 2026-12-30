import KithKit
import Foundation
import Observation

// A guest's own accounts (docs/plans/guest-own-connectors.md, P3): the models behind the agent page's "Your accounts",
// the connect sheet, the account page and You > Kai. The host answers `myAccounts`, `myAccountConnect`, `myAccountUse`
// and `myAccountDisconnect`; the owner's side (`guestAccounts`, `setGuestAccounts`) is `GuestAccountsModel`.

/// What the guest screens ask of the computer. `HostClient` answers it; tests and the demo use their own.
public protocol OwnAccountsHost: Sendable {
    func myAccounts() async throws -> HostContract.MyAccounts
    func myAccountConnect(connector: String) async throws -> HostContract.MyAccountLink
    func myAccountUse(agent: String, connector: String, on: Bool) async throws
    func myAccountDisconnect(connector: String) async throws
}

/// What the owner's screens ask of the computer.
public protocol GuestAccountsHost: Sendable {
    func guestAccounts(agent: String?, person: String?) async throws -> HostContract.GuestAccounts
    func setGuestAccounts(agent: String, person: String, on: Bool) async throws -> HostContract.GuestAccountsSet
}

/// Stands in where no computer can answer: every call is "unknown method", so the screens stay away.
public struct NoGuestAccountsHost: GuestAccountsHost {
    public init() {}
    public func guestAccounts(agent: String?, person: String?) async throws -> HostContract.GuestAccounts { throw HostError.http(404, "unknown method") }
    public func setGuestAccounts(agent: String, person: String, on: Bool) async throws -> HostContract.GuestAccountsSet { throw HostError.http(404, "unknown method") }
}

extension HostClient: OwnAccountsHost, GuestAccountsHost {
    public func myAccounts() async throws -> HostContract.MyAccounts {
        try await call(.myAccounts, HostContract.MyAccountsParams())
    }

    public func myAccountConnect(connector: String) async throws -> HostContract.MyAccountLink {
        try await call(.myAccountConnect, HostContract.MyAccountConnectParams(connector: connector))
    }

    public func myAccountUse(agent: String, connector: String, on: Bool) async throws {
        let _: HostContract.MyAccountDone = try await call(.myAccountUse, HostContract.MyAccountUseParams(agent: agent, connector: connector, on: on))
    }

    public func myAccountDisconnect(connector: String) async throws {
        let _: HostContract.MyAccountDone = try await call(.myAccountDisconnect, HostContract.MyAccountDisconnectParams(connector: connector))
    }

    public func guestAccounts(agent: String?, person: String?) async throws -> HostContract.GuestAccounts {
        try await call(.guestAccounts, HostContract.GuestAccountsParams(agent: agent, person: person))
    }

    public func setGuestAccounts(agent: String, person: String, on: Bool) async throws -> HostContract.GuestAccountsSet {
        try await call(.setGuestAccounts, HostContract.SetGuestAccountsParams(agent: agent, person: person, on: on))
    }
}

/// An app a guest can connect. Google Drive is the only one the host connects read only today.
public struct OwnService: Hashable, Sendable {
    public var connector: String
    public var name: String
    public var website: String
    /// What the app's sign-in page is at, for "Remove access at Google".
    public var manageURL: String
    /// "files" in "can find and read files".
    public var noun: String

    public static let googleDrive = OwnService(connector: "composio-googledrive", name: "Google Drive", website: "https://drive.google.com",
                                               manageURL: "https://myaccount.google.com/connections", noun: "Drive")
    public static let all = [googleDrive]

    public static func named(_ connector: String) -> OwnService {
        all.first { $0.connector == connector } ?? OwnService(connector: connector, name: connector, website: "", manageURL: "", noun: connector)
    }
}

/// How one service shows: on one agent's page, or for the account as a whole (its page and You > Kai).
public enum OwnAccountRowState: Equatable, Sendable {
    case notConnected
    case connecting
    case connected(email: String?, using: Bool)
    case signedOut
    /// Kai's switch is off (for this agent, or for every agent) while the guest still has the account.
    case turnedOff
    /// A sign-in that didn't finish.
    case failed
}

/// The guest's side: the host's answer, per agent and per service.
@MainActor
@Observable
public final class OwnAccountsModel {
    public private(set) var accounts: [HostContract.OwnAccount] = []
    public private(set) var agents: [HostContract.OwnAccountAgent] = []
    public private(set) var loaded = false
    /// An older host has no `myAccounts`: every screen stays away.
    public private(set) var unsupported = false
    public var error: String?
    /// "agent/connector" pairs with a Use change in flight: a quick second tap waits for the first.
    public private(set) var busy: Set<String> = []

    private let host: any OwnAccountsHost
    /// Choices from sheets closed early; the screens pass the computer's own.
    private let kept: OwnAccountKept
    /// `error` is from a read, so the next good read takes it away.
    private var readFailed = false

    public init(host: any OwnAccountsHost, kept: OwnAccountKept? = nil) {
        self.host = host
        self.kept = kept ?? OwnAccountKept()
    }

    /// For previews and the demo: a fixed answer, no host.
    public init(host: any OwnAccountsHost, accounts: [HostContract.OwnAccount], agents: [HostContract.OwnAccountAgent]) {
        self.host = host
        kept = OwnAccountKept()
        self.accounts = accounts
        self.agents = agents
        loaded = true
    }

    /// `myAccounts` also finishes a sign-in that has completed, so a refresh is how the page learns of one.
    public func load() async {
        do {
            let mine = try await host.myAccounts()
            accounts = mine.accounts
            agents = mine.agents
            unsupported = false
            if readFailed { self.error = nil }
            readFailed = false
            loaded = true
            // Its own task: leaving the screen that is reading must not cancel the calls half way.
            if !kept.connectors.isEmpty { await Task { await applyKept() }.value }
        } catch {
            // A read the screen itself gave up on says nothing.
            if Task.isCancelled { return }
            if KithScheduleListing.isUnknownMethod(error) {
                unsupported = true
            } else {
                self.error = Self.say(error)
                readFailed = true
            }
            loaded = true
        }
    }

    /// A sheet closed at Google left its choice behind: once that sign-in is connected, turn those agents on.
    private func applyKept() async {
        for connector in kept.connectors {
            guard let tried = kept.read(connector, state: account(connector)?.state) else { continue }
            let keys = Set(tried.agents.map { "\($0)/\(connector)" }).subtracting(busy)
            busy.formUnion(keys)
            for agent in tried.agents where kept.take(connector, agent: agent, of: tried.id) {
                guard allowed(agent: agent), account(connector)?.usedBy.contains(agent) == false else { continue }
                do {
                    try await host.myAccountUse(agent: agent, connector: connector, on: true)
                    if let i = accounts.firstIndex(where: { $0.connector == connector }), !accounts[i].usedBy.contains(agent) {
                        accounts[i].usedBy.append(agent)
                    }
                } catch {
                    if let said = Self.refusal(error) {
                        self.error = said
                        readFailed = false
                    } else {
                        kept.missed(connector, agent: agent, of: tried.id)
                    }
                }
            }
            busy.subtract(keys)
            kept.end(connector, of: tried.id)
        }
    }

    /// The host's own answer. Nil for anything else (a dropped link, a timeout), which can work on a second try.
    static func refusal(_ error: Error) -> String? {
        (error as? HostError).flatMap { $0.isTransient ? nil : $0.errorDescription }
    }

    public var waitingOnGoogle: Bool { accounts.contains { $0.state == .connecting } }

    /// Reads again while a sign-in is waiting on Google, so "Waiting for Google…" ends by itself. The screen cancels it
    /// when it goes out of sight.
    public func watch(maxPolls: Int = 90, pause: @Sendable () async -> Void = { try? await Task.sleep(for: .seconds(2)) }) async {
        for _ in 0..<maxPolls {
            guard waitingOnGoogle else { return }
            await pause()
            if Task.isCancelled { return }
            await load()
        }
    }

    static func say(_ error: Error) -> String {
        (error as? LocalizedError)?.errorDescription ?? "Couldn't reach the computer. Try again."
    }

    /// The section is hidden until Kai's switch is on for the agent, or the guest already has an account here.
    public func shows(agent: String) -> Bool { !unsupported && agents.contains { $0.agent == agent } }

    public func allowed(agent: String) -> Bool { agents.first { $0.agent == agent }?.allowed ?? false }

    /// The agents Kai lets use accounts now.
    public var allowedAgents: [String] { agents.filter(\.allowed).map(\.agent) }

    public func account(_ connector: String) -> HostContract.OwnAccount? { accounts.first { $0.connector == connector } }

    /// Kai's switch decides first, then what the account itself says.
    public func state(agent: String, connector: String) -> OwnAccountRowState {
        guard let account = account(connector) else { return allowed(agent: agent) ? .notConnected : .turnedOff }
        if !allowed(agent: agent) { return .turnedOff }
        switch account.state {
        case .connected: return .connected(email: account.email, using: account.usedBy.contains(agent))
        case .connecting: return .connecting
        case .signedOut: return .signedOut
        case .failed: return .failed
        }
    }

    /// The account as a whole, for its page and You > Kai: Kai's switch counts as off only when no agent is allowed.
    public func state(connector: String) -> OwnAccountRowState {
        if allowedAgents.isEmpty { return .turnedOff }
        guard let account = account(connector) else { return .notConnected }
        switch account.state {
        case .connected: return .connected(email: account.email, using: !account.usedBy.isEmpty)
        case .connecting: return .connecting
        case .signedOut: return .signedOut
        case .failed: return .failed
        }
    }

    /// The services to list: the known ones, plus any other app the guest connected.
    public var services: [OwnService] {
        var found = OwnService.all
        for account in accounts where !found.contains(where: { $0.connector == account.connector }) { found.append(.named(account.connector)) }
        return found
    }

    /// "Use with <agent>" switched. The row moves at once and goes back when the computer refuses.
    public func setUse(agent: String, connector: String, on: Bool) async {
        let key = "\(agent)/\(connector)"
        guard !busy.contains(key), let i = accounts.firstIndex(where: { $0.connector == connector }) else { return }
        busy.insert(key)
        defer { busy.remove(key) }
        kept.remove(connector, agent: agent)
        let before = accounts[i]
        accounts[i].usedBy.removeAll { $0 == agent }
        if on { accounts[i].usedBy.append(agent) }
        do {
            try await host.myAccountUse(agent: agent, connector: connector, on: on)
            error = nil
            readFailed = false
        } catch {
            if let j = accounts.firstIndex(where: { $0.connector == connector }) { accounts[j] = before }
            self.error = Self.say(error)
            readFailed = false
            // The refusal may be Kai's switch: read it again so the row says so.
            await load()
        }
    }

    /// Disconnect: the sign-in is deleted on Kai's side. True when it went through.
    @discardableResult
    public func disconnect(_ connector: String) async -> Bool {
        kept.drop(connector)
        do {
            try await host.myAccountDisconnect(connector: connector)
            accounts.removeAll { $0.connector == connector }
            error = nil
            readFailed = false
            await load()
            return true
        } catch {
            self.error = Self.say(error)
            readFailed = false
            return false
        }
    }

    /// The agents named for the account page's "Used by" line and You > Kai: "Used by designer", or "Used by no agent".
    public func usedLine(_ connector: String, name: (String) -> String) -> String {
        let used = (account(connector)?.usedBy ?? []).map(name)
        return used.isEmpty ? "Used by no agent" : "Used by \(OwnAccountWords.list(used))"
    }
}

/// An agent that couldn't be given the account.
public struct OwnUseFailure: Equatable, Sendable {
    public var agent: String
    /// The host's own words; nil when the connection dropped, so the same call is worth making again.
    public var refusal: String?

    public init(agent: String, refusal: String?) {
        self.agent = agent
        self.refusal = refusal
    }
}

/// The connect sheet: three promises, "Use with", then Google in the browser while the sheet waits.
@MainActor
@Observable
public final class OwnAccountConnectModel {
    public enum Phase: Equatable, Sendable {
        case intro
        /// The host is making the sign-in page.
        case starting
        case waiting(URL)
        case tooLong(URL)
        /// Connected at Google. `failed`: the chosen agents that still can't use the account.
        case done(email: String?, failed: [OwnUseFailure])
        case failed
    }

    public let service: OwnService
    /// The agents Kai allows, each with its Use with switch (on from the start).
    public let agents: [String]
    public var use: [String: Bool]
    public private(set) var phase: Phase = .intro
    /// The host's own sentence when it refused the start (the hourly limit).
    public private(set) var refusal: String?
    /// A second try at the agents a dropped connection missed is in flight.
    public private(set) var retrying = false
    /// The sign-in that is running, from the tap until it ends.
    public private(set) var signIn: Task<Void, Never>?
    private var signingIn = false
    /// What the host listed for the app before the page opened, and whether it has shown this attempt as connecting.
    private var before: HostContract.OwnAccountState?
    private var listed = false
    /// Connected, and the chosen agents are being turned on.
    private var finishing = false

    private let host: any OwnAccountsHost
    private let pause: @Sendable () async -> Void
    private let maxPolls: Int
    private let kept: OwnAccountKept

    public init(host: any OwnAccountsHost, service: OwnService = .googleDrive, agents: [String], kept: OwnAccountKept? = nil, maxPolls: Int = 90,
                pause: @escaping @Sendable () async -> Void = { try? await Task.sleep(for: .seconds(2)) }) {
        self.host = host
        self.service = service
        self.agents = agents
        self.kept = kept ?? OwnAccountKept()
        self.maxPolls = maxPolls
        self.pause = pause
        use = Dictionary(uniqueKeysWithValues: agents.map { ($0, true) })
    }

    public var chosen: [String] { agents.filter { use[$0] == true } }

    #if DEBUG
    /// The screenshots show a phase without a host to reach it.
    func demoSet(_ phase: Phase) { self.phase = phase }
    #endif

    /// The buttons' way in. Taken at the tap, not when the task first runs, so a second tap starts nothing and never
    /// cancels the first one's request.
    public func begin(open: @escaping @MainActor (URL) -> Void) {
        guard !signingIn else { return }
        signingIn = true
        signIn = Task {
            await start(open: open)
            signingIn = false
        }
    }

    /// The sheet is gone: stop waiting. With Google's page still open the choice is kept for later; an account that was
    /// already connected before this sign-in would take it at once, so then it isn't.
    public func stop() {
        if isWaiting, !finishing, before != .connected, !chosen.isEmpty {
            kept.keep(service.connector, agents: chosen, listed: listed)
        }
        signIn?.cancel()
    }

    /// "Continue to Google" (and Try again): asks for the sign-in page, hands it to `open`, then waits for the host to see it finish.
    public func start(open: @MainActor (URL) -> Void) async {
        guard phase == .intro || phase == .failed || isTooLong else { return }
        kept.drop(service.connector)
        refusal = nil
        phase = .starting
        let link: HostContract.MyAccountLink
        do {
            link = try await host.myAccountConnect(connector: service.connector)
        } catch {
            refusal = OwnAccountsModel.say(error)
            phase = .intro
            return
        }
        guard let url = URL(string: link.url) else { phase = .failed; return }
        // Looked at before the page opens, while the sign-in can't have ended: it tells whether the host lists this
        // attempt or an older account in its place. A later look may be too late, the app sleeps behind the browser.
        before = (try? await host.myAccounts())?.accounts.first { $0.connector == service.connector }?.state
        listed = before == .connecting
        // The sheet was closed while the page was being made: don't send the person to a browser they didn't ask for.
        if Task.isCancelled { phase = .intro; return }
        open(url)
        phase = .waiting(url)
        await wait(url)
    }

    private var isTooLong: Bool { if case .tooLong = phase { true } else { false } }
    private var isWaiting: Bool { if case .waiting = phase { true } else { isTooLong } }

    /// Polls `myAccounts` (which finishes a completed sign-in) until the account is connected, the attempt has ended
    /// without one, or it has been long enough. An ended attempt is `failed`, or gone from the list on an older host.
    /// An older account listed in its place says nothing about this attempt until the host has shown it as connecting.
    private func wait(_ url: URL) async {
        for _ in 0..<maxPolls {
            await pause()
            if Task.isCancelled { return }
            guard let mine = try? await host.myAccounts() else { continue }
            // Closed during the read: what happens next belongs to the kept choice.
            if Task.isCancelled { return }
            guard let account = mine.accounts.first(where: { $0.connector == service.connector }) else {
                phase = .failed
                return
            }
            switch account.state {
            case .connected:
                // One that was connected before this sign-in is not its success.
                if before == .connected && !listed { continue }
                await finish(email: account.email)
                return
            case .connecting:
                listed = true
            case .failed, .signedOut:
                if listed {
                    phase = .failed
                    return
                }
            }
        }
        phase = .tooLong(url)
    }

    /// One `myAccountUse` per agent the guest left on. Kai's switch can have gone off meanwhile, or the link dropped:
    /// the sheet says which agents missed out and why.
    private func finish(email: String?) async {
        finishing = true
        defer { finishing = false }
        // Its own task, so closing the sheet now doesn't cancel the calls.
        let failed = await Task { await turnOn(chosen) }.value
        phase = .done(email: email, failed: failed)
    }

    /// "Try again" on the finished sheet: only the agents the connection missed. A refusal stands.
    public func retryUse() async {
        guard !retrying, case .done(let email, let failed) = phase else { return }
        let dropped = failed.filter { $0.refusal == nil }.map(\.agent)
        guard !dropped.isEmpty else { return }
        retrying = true
        defer { retrying = false }
        let again = await turnOn(dropped)
        phase = .done(email: email, failed: failed.filter { $0.refusal != nil } + again)
    }

    private func turnOn(_ agents: [String]) async -> [OwnUseFailure] {
        var failed: [OwnUseFailure] = []
        for agent in agents {
            do {
                try await host.myAccountUse(agent: agent, connector: service.connector, on: true)
            } catch {
                failed.append(.init(agent: agent, refusal: OwnAccountsModel.refusal(error)))
            }
        }
        return failed
    }
}

/// The owner's side of the switch: one person's shares of one computer, read from `guestAccounts`.
@MainActor
@Observable
public final class GuestAccountsModel {
    public private(set) var shares: [HostContract.GuestShare] = []
    public private(set) var loaded = false
    public private(set) var unsupported = false
    public var error: String?
    public private(set) var busy = false

    private let host: any GuestAccountsHost

    public init(host: any GuestAccountsHost) { self.host = host }

    public init(host: any GuestAccountsHost, shares: [HostContract.GuestShare]) {
        self.host = host
        self.shares = shares
        loaded = true
    }

    public func load(person: String? = nil) async {
        do {
            shares = try await host.guestAccounts(agent: nil, person: person).shares
            unsupported = false
        } catch {
            if KithScheduleListing.isUnknownMethod(error) { unsupported = true } else { self.error = OwnAccountsModel.say(error) }
        }
        loaded = true
    }

    public func share(agent: String, person: String) -> HostContract.GuestShare? {
        shares.first { $0.agent == agent && $0.person == person }
    }

    public func isOn(agent: String, person: String) -> Bool { share(agent: agent, person: person)?.ownAccounts ?? false }

    /// The apps the guest chose for this agent (names only; the host never says an email).
    public func services(agent: String, person: String) -> [OwnService] {
        (share(agent: agent, person: person)?.services ?? []).map(OwnService.named)
    }

    /// Turning it off asks first, but only while the guest is using an account.
    public func asksBeforeOff(agent: String, person: String) -> Bool {
        isOn(agent: agent, person: person) && !services(agent: agent, person: person).isEmpty
    }

    /// Sets the switch. True when the host took it; the row follows the host's answer.
    @discardableResult
    public func set(_ on: Bool, agent: String, person: String) async -> Bool {
        guard !busy else { return false }
        busy = true
        defer { busy = false }
        do {
            let said = try await host.setGuestAccounts(agent: agent, person: person, on: on)
            if let i = shares.firstIndex(where: { $0.agent == agent && $0.person == person }) {
                shares[i].ownAccounts = said.ownAccounts
                if !said.ownAccounts { shares[i].services = [] }
            }
            error = nil
            return true
        } catch {
            self.error = OwnAccountsModel.say(error)
            return false
        }
    }
}

/// The words of the guest-accounts screens, in one place (docs spec: guest-accounts/design.md). No pronouns.
public enum OwnAccountWords {
    public static func list(_ names: [String]) -> String {
        switch names.count {
        case 0: ""
        case 1: names[0]
        default: names.dropLast().joined(separator: ", ") + " and " + names[names.count - 1]
        }
    }

    public static func possessive(_ name: String) -> String { InviteeCrew.possessive(name) }

    public static func switchTitle(_ person: String) -> String { "Can use \(possessive(PersonName.mention(person))) accounts" }
    public static let switchSubtitle = "Like Google Drive, read only"

    /// Under the switch while it is on.
    public static func privacy(person: String, agent: String, computer: String) -> String {
        let who = PersonName.mention(person), theirs = possessive(who)
        return "\(PersonName.sentence(person)) signs in on \(theirs) own device, read only. The sign-in is kept in your Composio account; what \(agent) reads for \(who) is saved on \(computer). \(agent) uses it in \(theirs) chats only."
    }

    public static func turnOffTitle(person: String, agent: String) -> String { "Stop \(agent) using \(possessive(PersonName.mention(person))) accounts?" }
    public static func turnOffMessage(person: String, agent: String, service: String) -> String {
        "\(agent) stops reading \(possessive(PersonName.mention(person))) \(service) now. \(PersonName.sentence(person)) stays connected and sees it's off."
    }

    /// "Added 6 Dec" from a time in milliseconds.
    public static func added(atMs: Int64, locale: Locale = .current) -> String {
        let f = DateFormatter()
        f.locale = locale
        f.dateFormat = "d MMM"
        return "Added \(f.string(from: Date(timeIntervalSince1970: Double(atMs) / 1000)))"
    }

    public static func chose(service: String, person: String, agent: String) -> String { "\(service) · \(PersonName.sentence(person)) chose it for \(agent)" }

    public static func agentFooter(agent: String) -> String { "\(agent) uses these only in your chats with it." }
    public static func ownerDecides(owner: String) -> String { "\(owner) decides which agents can use your accounts." }
    public static func askOwnerDraft(agent: String, service: String) -> String { "Could \(agent) use my \(service) again?" }

    /// The connect sheet names the one agent that is switched on, or Kai's agents when it is none or several; it follows the switches.
    public static func connectTitle(agents: [String], owner: String, service: String) -> String {
        agents.count == 1 ? "Let \(agents[0]) read your \(service)" : "Let \(possessive(owner)) agents read your \(service)"
    }
    /// "designer" for one agent switched on, "Kai's agents" for none or several (no pronoun: the scan test holds the line).
    static func subject(_ agents: [String], owner: String) -> String { agents.count == 1 ? agents[0] : "\(possessive(owner)) agents" }

    public static func readOnlyLine(agents: [String], owner: String) -> String {
        "\(subject(agents, owner: owner)) can find and read files. Nothing gets changed, shared or deleted."
    }
    public static func chatsOnly(owner: String) -> String { "Not in \(possessive(owner)) chats, rooms or anyone else's." }
    public static func keptLine(agents: [String], owner: String, computer: String) -> String {
        "What \(subject(agents, owner: owner)) \(agents.count == 1 ? "reads" : "read") is saved on \(computer). The sign-in sits in \(possessive(owner)) Composio account, so \(owner) could open your Drive too."
    }
    public static let fineprint = "Google will ask you to allow Composio, the service Kith signs in with. Take it back any time, here or at Google."

    public static func accountFooter(owner: String) -> String { "\(owner) could open your Drive through Composio. Disconnect any time." }
    public static func disconnectTitle(service: String) -> String { "Disconnect \(service)?" }
    public static func disconnectMessage(owner: String) -> String {
        "\(possessive(owner)) agents stop reading it now, and the sign-in is deleted from \(possessive(owner)) side."
    }
    public static let disconnected = "Disconnected. The sign-in is deleted."

    /// The finished sheet. `used` is the agents that can read now.
    public static func connected(_ used: [String]) -> String {
        used.isEmpty ? "Connected." : "Connected. \(list(used)) can read your Drive now."
    }
    public static let stillWaiting = "Still waiting. Try again for a new sign-in page, or close this and try later."
    public static let connectedNoAgent = "Connected, but no agent can use it yet."
    public static func notReached(computer: String) -> String { "Couldn't reach \(computer)." }

    /// The chat line when the owner stops sharing, and the leave sheet.
    public static func removedLine(owner: String, service: String) -> String {
        "Any \(service) sign-in connected for \(possessive(PersonName.mention(owner))) agents was deleted."
    }
    public static func leaveTitle(owner: String) -> String { "Leave \(possessive(owner)) agents?" }
    public static func leaveMessage(agents: [String], owner: String, service: String) -> String {
        "\(list(agents)) leave your Kith, and your \(service) sign-in is deleted from \(possessive(owner)) side. Your chat with \(owner) stays."
    }
}
