import Foundation

/// One connector as an agent has it (`kith <agent> connectors --json`, passed on by the host's `kithTools`). Lenient like the
/// desktop's kith-tools.ts: a kith a little newer or older than the app still draws what it can.
public struct KithAgentConnector: Decodable, Equatable, Identifiable, Sendable {
    public var name: String
    public var description: String
    public var profile: String?
    /// The CLI's words: ok, missing secrets, signed out, no such profile, unknown service, not granted. Other words are shown as they are.
    public var status: String
    public var missing: [String]
    /// The agent's package asks for it, so removing it here would not stop the agent wanting it.
    public var declared: Bool
    public var id: String { name }

    enum CodingKeys: String, CodingKey { case name, description, profile, status, missing, declared }

    public init(name: String, description: String = "", profile: String? = nil, status: String = "ok", missing: [String] = [], declared: Bool = false) {
        self.name = name; self.description = description; self.profile = profile
        self.status = status; self.missing = missing; self.declared = declared
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = (try? c.decode(String.self, forKey: .name)) ?? ""
        description = (try? c.decode(String.self, forKey: .description)) ?? ""
        let p = try? c.decode(String.self, forKey: .profile)
        profile = p?.isEmpty == false ? p : nil
        let s = (try? c.decode(String.self, forKey: .status)) ?? ""
        status = s.isEmpty ? "ok" : s
        missing = (try? c.decode([String].self, forKey: .missing)) ?? []
        declared = (try? c.decode(Bool.self, forKey: .declared)) ?? false
    }

    /// Held by the agent; the CLI lists connectors it could grant too, as "not granted".
    public var isGranted: Bool { status != "not granted" }

    /// Ready, Signed out, Needs a key or Gone; anything else the CLI says is shown as it is.
    public var statusText: String {
        switch status {
        case "ok": "Ready"
        case "signed out": "Signed out"
        case "missing secrets": missing.isEmpty ? "Needs a key" : "Needs a key: \(missing.joined(separator: ", "))"
        case "unknown service": "Gone"
        case "no such profile": "Gone: its saved login is missing"
        default: status.prefix(1).uppercased() + status.dropFirst()
        }
    }

    public var isReady: Bool { status == "ok" }

    /// One word for a row's trailing slot: Ready, Signed out, Needs a key or Gone. `statusText` has the detail.
    public var statusWord: String {
        switch status {
        case "ok": "Ready"
        case "signed out": "Signed out"
        case "missing secrets": "Needs a key"
        case "unknown service", "no such profile": "Gone"
        default: statusText
        }
    }
}

/// What `kithTools` answers: the connectors of the agent, plus the ones its package declares and it was never given
/// (status "not granted", `declared`), which the page offers to connect. A half that couldn't be read comes with its own error.
public struct KithAgentTools: Decodable, Equatable, Sendable {
    public var connectors: [KithAgentConnector]
    public var connectorsError: String?

    enum CodingKeys: String, CodingKey { case connectors, connectorsError }

    public init(connectors: [KithAgentConnector] = [], connectorsError: String? = nil) {
        self.connectors = connectors; self.connectorsError = connectorsError
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        connectors = ((try? c.decode([KithAgentConnector].self, forKey: .connectors)) ?? []).filter { !$0.name.isEmpty && ($0.isGranted || $0.declared) }
        let e = try? c.decode(String.self, forKey: .connectorsError)
        connectorsError = e?.isEmpty == false ? e : nil
    }
}

/// A row of `kith connectors --json`: a connector installed on this computer, and the agents that have it.
public struct KithAvailableConnector: Decodable, Equatable, Identifiable, Sendable {
    public var name: String
    public var display: String?
    public var auth: String?
    public var connected: [String]
    public var id: String { name }

    enum CodingKeys: String, CodingKey { case name, display, auth, connected }

    public init(name: String, display: String? = nil, auth: String? = nil, connected: [String] = []) {
        self.name = name; self.display = display; self.auth = auth; self.connected = connected
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = (try? c.decode(String.self, forKey: .name)) ?? ""
        let d = try? c.decode(String.self, forKey: .display)
        display = d?.isEmpty == false ? d : nil
        let a = try? c.decode(String.self, forKey: .auth)
        auth = a?.isEmpty == false ? a : nil
        connected = (try? c.decode([String].self, forKey: .connected)) ?? []
    }

    public var title: String { display ?? name }
}

public extension [KithAvailableConnector] {
    /// The agents (kith names) that have connector `id`; none when the list doesn't know it.
    func holders(of id: String) -> [String] { first { $0.name == id }?.connected ?? [] }
}
