import KithKit
import Foundation

/// The "Use with" choice of a connect sheet closed while Google's page was open, by app: the next read that finds that
/// sign-in connected turns those agents on. In memory only, on the computer's `BotStore`: nothing is written down, so a
/// choice can't pass to another account.
@MainActor
public final class OwnAccountKept {
    private struct Choice {
        /// Tells a try in flight that its choice was dropped, even when a newer one has taken its place.
        let id = UUID()
        var waiting: [String]
        var missed: [String] = []
        /// The host has shown this sign-in as connecting, so a failed or signed-out account is this attempt.
        var listed: Bool
        var retried = false
        var trying = false
    }

    private var choices: [String: Choice] = [:]

    public init() {}

    var connectors: [String] { Array(choices.keys) }

    func keep(_ connector: String, agents: [String], listed: Bool) {
        choices[connector] = Choice(waiting: agents, listed: listed)
    }

    /// A new sign-in or a disconnect.
    func drop(_ connector: String) { choices[connector] = nil }

    /// The person flipped this switch by hand: that is the choice now.
    func remove(_ connector: String, agent: String) {
        choices[connector]?.waiting.removeAll { $0 == agent }
        choices[connector]?.missed.removeAll { $0 == agent }
    }

    /// What a read of the account means for the choice. Returns the agents to try when the sign-in is connected and
    /// nobody else is already trying them.
    func read(_ connector: String, state: HostContract.OwnAccountState?) -> (id: UUID, agents: [String])? {
        guard let choice = choices[connector] else { return nil }
        switch state {
        // Today's host drops a sign-in that didn't finish from the list.
        case nil: drop(connector)
        case .connecting: choices[connector]?.listed = true
        case .failed, .signedOut: if choice.listed { drop(connector) }
        case .connected:
            if choice.trying { return nil }
            choices[connector]?.trying = true
            return (choice.id, choice.waiting)
        }
        return nil
    }

    /// Takes one agent for its call. False when the choice was dropped, or the switch flipped by hand, meanwhile.
    func take(_ connector: String, agent: String, of id: UUID) -> Bool {
        guard choices[connector]?.id == id, choices[connector]?.waiting.contains(agent) == true else { return false }
        choices[connector]?.waiting.removeAll { $0 == agent }
        return true
    }

    /// The link dropped under this agent's call.
    func missed(_ connector: String, agent: String, of id: UUID) {
        if choices[connector]?.id == id { choices[connector]?.missed.append(agent) }
    }

    /// The try is over. What a dropped link missed gets one more, at a later read.
    func end(_ connector: String, of id: UUID) {
        guard var choice = choices[connector], choice.id == id else { return }
        guard !choice.retried, !choice.missed.isEmpty else { return drop(connector) }
        choice.waiting = choice.missed
        choice.missed = []
        choice.retried = true
        choice.trying = false
        choices[connector] = choice
    }
}
