import Foundation
import KithKit

/// A computer that needs the person: offline, out of reach, or turning this iPhone away. Settings
/// shows one card per problem (docs/design: Account + Settings). It clears itself when the
/// connection changes; there is nothing to dismiss.
public struct ComputerProblem: Equatable, Identifiable, Sendable {
    public enum Kind: Equatable, Sendable {
        case offline(lastSeen: Date?)
        case unreachable
        case unauthorized(message: String)
        /// The run gate holds agents because too many Claude processes run (the host says so: busy and slots).
        case overloaded(processes: Int?, waiting: Int)
        /// The run gate holds agents until memory frees up.
        case shortOnMemory(waiting: Int)
        /// A volume with Kith on it is nearly full; `holdsAgents` is whether the agents' work lives on it.
        case lowSpace(disk: String, freeBytes: Int64, holdsAgents: Bool)
    }

    /// The computer's ID: a computer in both the owned and the account lists is still one card.
    public let id: ComputerID
    public let name: String
    public let kind: Kind
    /// A computer joined by invite has no page to open.
    public let hasPage: Bool

    public init(id: ComputerID, name: String, kind: Kind, hasPage: Bool) {
        self.id = id
        self.name = name
        self.kind = kind
        self.hasPage = hasPage
    }

    /// Whether a single computer is in trouble. A version mismatch is the update card's, never this one;
    /// "connecting" is Crew's "catching up"; an older copy of an offline Mac is cleaned up, not reconnected.
    /// `AccountStore.isStale` is always true for an unauthorized computer, so it only gates the offline kinds:
    /// the unauthorized card's Pair again is the fix for those.
    @MainActor public init?(store: BotStore, isStale: Bool, hasPage: Bool) {
        guard let first = Self.list(store: store, isStale: isStale, hasPage: hasPage).first else { return nil }
        self = first
    }

    /// Every problem of one computer, the most urgent first: unauthorized > offline > unreachable > held runs > low space.
    /// A connection problem hides the health (an unreachable Mac's numbers are old); stale health raises nothing.
    @MainActor public static func list(store: BotStore, isStale: Bool, hasPage: Bool) -> [ComputerProblem] {
        guard store.mismatch == nil else { return [] }
        let kinds: [Kind]
        switch store.connection {
        case let .computerOffline(lastSeen): kinds = [.offline(lastSeen: lastSeen)]
        case .offline: kinds = [.unreachable]
        case let .unauthorized(message): kinds = [.unauthorized(message: message)]
        case .online: kinds = hasPage ? MachineHealth.problemKinds(store.machineHealth) : []
        case .connecting, .unpaired: return []
        }
        if isStale { guard case .unauthorized = kinds.first else { return [] } }
        return kinds.map { ComputerProblem(id: store.computer.id, name: store.hostName, kind: $0, hasPage: hasPage) }
    }

    /// Problems of the computers shown in Crew, in computer order.
    @MainActor public static func all(in accounts: AccountStore, hidden: String) -> [ComputerProblem] {
        let shown = Set(ComputerSelection(all: accounts.computers.map(\.id), hidden: hidden).shown)
        var seen = Set<ComputerID>()
        return accounts.computers.compactMap { computer in
            guard shown.contains(computer.id), seen.insert(computer.id).inserted,
                  let store = accounts.store(for: computer.id) else { return nil }
            // One card per computer: the higher problem; its page shows both.
            return ComputerProblem(store: store, isStale: accounts.isStale(computer.id),
                                   hasPage: accounts.role(for: computer.id) != .member)
        }
    }

    /// The health line under the account row, over shown computers: "3 Macs · 1 offline".
    @MainActor public static func healthLine(in accounts: AccountStore, hidden: String) -> String {
        let shown = Set(ComputerSelection(all: accounts.computers.map(\.id), hidden: hidden).shown)
        let count = accounts.computers.filter { shown.contains($0.id) }.count
        guard count > 0 else { return "No Macs yet" }
        let problems = all(in: accounts, hidden: hidden)
        let noun = count == 1 ? "1 Mac" : "\(count) Macs"
        if problems.isEmpty { return "\(noun) · all running" }
        // Same kind of problem: name it; mixed (or an unauthorized one): "need a look".
        let words = Set(problems.map { $0.kind.word })
        let word = words.count == 1 ? words.first! : nil
        return "\(noun) · \(problems.count) \(word ?? "need a look")"
    }
}

extension ComputerProblem.Kind {
    /// What the health line calls it when every problem is of this kind; nil for one that is never named alone.
    var word: String? {
        switch self {
        case .offline, .unreachable: "offline"
        case .unauthorized: nil
        case .overloaded, .shortOnMemory: "busy"
        case .lowSpace: "low on space"
        }
    }
}
