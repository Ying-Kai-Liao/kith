import Foundation

// The Connect card (host `cards/connect.rs`, the `request_connection` tool): an agent's run needs an app the owner has
// not given it, and the owner connects it with one tap. These types carry names and states only, never a token or a key.

/// `data.connect` of a card with `data.card` `connect`.
public struct ConnectRequest: Codable, Hashable, Sendable {
    /// The connector id (`composio-googlecalendar`); the words shown are `title`.
    public var service: String
    public var title: String
    public var logo: String?
    /// `composio` | `native`
    public var kind: String
    /// `grant`: the owner is already connected, one tap gives the agent the app. `signin`: not connected or signed out.
    public var plan: String
    /// The agent's id; the card names it by the chat's own bot.
    public var agent: String
    /// The agent's reason, from the agent: shown in two lines at most.
    public var why: String
    /// The owner's account of the app, as the apps label it.
    public var account: String?
    /// `pending` | `connected` | `voided` | `denied` | `expired`
    public var state: String

    public init(service: String, title: String, logo: String? = nil, kind: String = "composio", plan: String = "signin",
                agent: String = "", why: String = "", account: String? = nil, state: String = "pending") {
        self.service = service
        self.title = title
        self.logo = logo
        self.kind = kind
        self.plan = plan
        self.agent = agent
        self.why = why
        self.account = account
        self.state = state
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        service = try c.decode(String.self, forKey: .service)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? service
        logo = try c.decodeIfPresent(String.self, forKey: .logo)
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "composio"
        plan = try c.decodeIfPresent(String.self, forKey: .plan) ?? "signin"
        agent = try c.decodeIfPresent(String.self, forKey: .agent) ?? ""
        why = try c.decodeIfPresent(String.self, forKey: .why) ?? ""
        account = try c.decodeIfPresent(String.self, forKey: .account)
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "pending"
    }

    public var grants: Bool { plan == "grant" }
}

/// What the card says, as plain functions so the words are tested without a view.
public enum ConnectWords {
    public static let connectOption = "connect"
    public static let denyOption = "deny"

    /// "Connect Google Calendar" (sign-in) / "Give Sam access to Google Calendar" (grant).
    public static func heading(_ r: ConnectRequest, agent: String) -> String {
        r.grants ? "Give \(agent) access to \(r.title)" : "Connect \(r.title)"
    }

    /// The caption under the reason, with the owner's account label when the host sent one.
    public static func caption(_ r: ConnectRequest, agent: String) -> String {
        let base = "Only \(agent) gets this connection."
        guard let account = r.account?.trimmingCharacters(in: .whitespacesAndNewlines), !account.isEmpty else { return base }
        return "\(base) \(account)"
    }

    public static func primary(_ r: ConnectRequest) -> String { r.grants ? "Give access" : "Connect" }

    public static func failed(_ r: ConnectRequest) -> String { "Couldn\u{2019}t connect \(r.title). Nothing changed." }

    public static func offline(computer: String?) -> String {
        guard let computer, !computer.isEmpty else { return "Your computer is offline. Try again when it\u{2019}s back." }
        return "\(computer) is offline. Try again when it\u{2019}s back."
    }

    /// How a card that is not waiting any more reads. Nil while it waits. A card the host closed without a state
    /// (expired, cancelled) is not connected either.
    public static func resolved(_ entry: Entry) -> (connected: Bool, text: String)? {
        guard let r = entry.data.connect else { return nil }
        switch r.state {
        case "pending":
            switch entry.data.status {
            case "expired", "cancelled": return (false, "Not connected")
            default: return nil
            }
        case "connected": return (true, "Connected")
        default: return (false, "Not connected")
        }
    }
}

public extension EntryData {
    /// A Connect card the app draws itself. One from before `data.connect` (or one this version can't read) is a plain
    /// permission card.
    var isConnectCard: Bool { card == "connect" && connect != nil }
}

/// What `connectStart` asks the phone to do next.
public enum ConnectStep: Sendable {
    /// Open the app's sign-in page; the card settles once the owner is signed in.
    case signIn(URL)
    /// A key app: show these fields, then send them with `mode`.
    case fields(mode: String, [ComposioConnect.Field])
    /// Nothing to do: the card settled (read it with `connectCheck`).
    case done

    public init(_ started: HostContract.ConnectStarted) {
        switch started.status {
        case .redirect:
            if let url = started.url.flatMap(URL.init(string:)) { self = .signIn(url) } else { self = .done }
        case .needsFields:
            // The fields travel as JSON values; the same shape the Apps page reads.
            let data = started.fields.flatMap { try? JSONEncoder().encode($0) }
            let fields = data.flatMap { try? JSONDecoder().decode([ComposioConnect.Field].self, from: $0) } ?? []
            self = .fields(mode: started.mode ?? "", fields)
        default:
            self = .done
        }
    }
}
