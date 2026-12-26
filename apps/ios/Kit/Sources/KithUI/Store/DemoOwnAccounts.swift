#if DEBUG
import KithKit
import Foundation

/// The `invitee-accounts-*` demos (the guest's own accounts on designer's page, the connect sheet, the account page, You > Kai) and
/// the owner's `share-accounts-*` and `person-accounts` demos. No host: fixed answers.
struct DemoOwnAccountsHost: OwnAccountsHost, GuestAccountsHost {
    var accounts: [HostContract.OwnAccount] = []
    var agents: [HostContract.OwnAccountAgent] = []

    func myAccounts() async throws -> HostContract.MyAccounts { .init(accounts: accounts, agents: agents) }
    func myAccountConnect(connector: String) async throws -> HostContract.MyAccountLink { .init(connector: connector, url: "https://connect.composio.dev/link/demo") }
    func myAccountUse(agent: String, connector: String, on: Bool) async throws {}
    func myAccountDisconnect(connector: String) async throws {}
    func guestAccounts(agent: String?, person: String?) async throws -> HostContract.GuestAccounts { DemoScreens.demoGuestShares }
    func setGuestAccounts(agent: String, person: String, on: Bool) async throws -> HostContract.GuestAccountsSet { .init(person: person, ownAccounts: on, dropped: 0) }
}

struct DemoOwnAccounts {
    var host: DemoOwnAccountsHost
    var model: OwnAccountsModel
    /// The account page to open on.
    var page: OwnService?
    /// Open the connect sheet at once, in this phase (nil: its first screen).
    var connecting = false
    var phase: OwnAccountConnectModel.Phase?
}

extension DemoScreens {
    static let demoEmail = "ben.l@gmail.com"

    private static func account(_ state: HostContract.OwnAccountState, using: [String] = []) -> HostContract.OwnAccount {
        .init(connector: OwnService.googleDrive.connector, name: "Google Drive", state: state, email: state == .connecting ? nil : demoEmail, usedBy: using)
    }

    /// What the guest's screens show for the demo asked for, or nil for any other demo.
    @MainActor
    public static var ownAccountsModel: OwnAccountsModel? { ownAccounts?.model }

    @MainActor
    static var ownAccounts: DemoOwnAccounts? {
        guard let name, name.hasPrefix("invitee-accounts-") else { return nil }
        let kind = String(name.dropFirst("invitee-accounts-".count))
        let allowed = [HostContract.OwnAccountAgent(agent: "designer", allowed: true), .init(agent: "product-lead", allowed: true)]
        let off = [HostContract.OwnAccountAgent(agent: "designer", allowed: false), .init(agent: "product-lead", allowed: false)]
        var accounts: [HostContract.OwnAccount] = []
        var agents = allowed
        var page: OwnService?
        var connecting = false
        var phase: OwnAccountConnectModel.Phase?
        let link = URL(string: "https://connect.composio.dev/link/demo")!
        switch kind {
        case "none": break
        case "connect": connecting = true
        case "waiting": connecting = true; phase = .waiting(link)
        case "toolong": connecting = true; phase = .tooLong(link)
        case "done": connecting = true; phase = .done(email: demoEmail, failed: [])
        case "done-refused": connecting = true; phase = .done(email: demoEmail, failed: [.init(agent: "product-lead", refusal: "Kai turned this off.")])
        case "done-none": connecting = true; phase = .done(email: demoEmail, failed: [.init(agent: "designer", refusal: "Kai turned this off."), .init(agent: "product-lead", refusal: nil)])
        case "failed": connecting = true; phase = .failed
        case "connecting": accounts = [account(.connecting)]
        case "connected": accounts = [account(.connected, using: ["designer"])]
        case "signedout": accounts = [account(.signedOut, using: ["designer"])]
        case "row-failed": accounts = [account(.failed)]
        case "off": accounts = [account(.connected)]; agents = [.init(agent: "designer", allowed: false), .init(agent: "product-lead", allowed: true)]
        case "page": accounts = [account(.connected, using: ["designer"])]; agents = [allowed[0], .init(agent: "product-lead", allowed: false)]; page = .googleDrive
        case "page-signedout": accounts = [account(.signedOut, using: ["designer"])]; agents = [allowed[0], .init(agent: "product-lead", allowed: false)]; page = .googleDrive
        case "page-connecting": accounts = [account(.connecting)]; page = .googleDrive
        case "page-failed": accounts = [account(.failed)]; page = .googleDrive
        case "page-missing": page = .googleDrive
        case "page-off": accounts = [account(.connected, using: ["designer"])]; agents = off; page = .googleDrive
        case "you-connecting": accounts = [account(.connecting)]
        case "you-signedout": accounts = [account(.signedOut, using: ["designer"])]
        case "you-off": accounts = [account(.connected, using: ["designer"])]; agents = off
        default: accounts = [account(.connected, using: ["designer"])]
        }
        let host = DemoOwnAccountsHost(accounts: accounts, agents: agents)
        return DemoOwnAccounts(host: host, model: OwnAccountsModel(host: host, accounts: accounts, agents: agents), page: page, connecting: connecting, phase: phase)
    }

    /// The owner's shares of "ada" with Ben: the switch on or off, Google Drive chosen when it is on.
    static var demoGuestShares: HostContract.GuestAccounts {
        let on = name == "share-accounts-on" || name == "share-accounts-page" || name == "share-accounts-confirm" || name == "person-accounts"
        return .init(shares: [.init(agent: "ada", person: "ben", ownAccounts: on, services: on && name != "share-accounts-on" ? [OwnService.googleDrive.connector] : [])])
    }

    @MainActor
    public static var guestAccounts: GuestAccountsModel? {
        guard let name, name.hasPrefix("share-accounts-") || name.hasPrefix("share-routines-") || name == "person-accounts" else { return nil }
        return GuestAccountsModel(host: DemoOwnAccountsHost(), shares: demoGuestShares.shares)
    }
}
#endif
