import KithKit
import SwiftUI

/// What an agent's connections do from its page: open one, or fix it (Connect, Reconnect, Add key).
struct ConnectionActions {
    let open: (KithAgentConnector) -> Void
    let fix: (KithAgentConnector) -> Void
}

/// The agent's connections as rows, problems first: each says its state and has one control. The last row adds one.
/// A row opens its page (state, Reconnect, Remove); the pill on it fixes the problem without opening the page.
struct AgentConnectionsSection: View {
    let agentName: String
    let tools: AgentToolsStore
    let offline: Bool
    let seeAll: () -> Void
    let add: () -> Void
    let retry: () -> Void
    let actions: ConnectionActions
    private let cap = 6

    var body: some View {
        PageSection("Connections", accessory: { PageSeeAll(action: seeAll) }) {
            switch tools.load {
            case .loading:
                PageSkeleton(rows: 2)
            case .tooOld:
                PageEmptyLine("This computer's Kith is too old to add connections here.")
            case .failed:
                PageErrorLine("Couldn't load connections.", retry: retry)
            case .loaded:
                if tools.readError != nil { PageErrorLine("Couldn't load connections.", retry: retry) }
                if tools.connectors.isEmpty && tools.readError == nil { PageEmptyLine("No connections yet.") }
                PageGrid {
                    ForEach(Self.ordered(tools.connectors).prefix(cap)) { c in
                        ConnectionRow(connector: c, title: tools.title(of: c), agentName: agentName,
                                      attempt: tools.attempts[c.name], offline: offline, actions: actions)
                    }
                    PageRow(title: "Add a connection", subtitle: "From the ones installed", trailing: .chevron, dimmed: offline, open: offline ? nil : add) {
                        TileIcon(systemName: "plus")
                    }
                }
            }
            if let error = tools.changeError {
                PageEmptyLine("Not changed: \(error)")
            }
        }
    }

    /// Problems first, then the connected ones; the CLI's order inside each.
    static func ordered(_ connectors: [KithAgentConnector]) -> [KithAgentConnector] {
        connectors.filter { $0.connectionState != .connected } + connectors.filter { $0.connectionState == .connected }
    }
}

/// A 46 pt v5 row: logo, name, state line, and one control. Not a PageRow because the pill must fire its own action while
/// the rest of the row opens the page.
private struct ConnectionRow: View {
    let connector: KithAgentConnector
    let title: String
    let agentName: String
    let attempt: AgentToolsStore.Attempt?
    let offline: Bool
    let actions: ConnectionActions

    private var state: ConnectionState { connector.connectionState }

    var body: some View {
        HStack(spacing: 8) {
            Button { actions.open(connector) } label: {
                HStack(spacing: 14) {
                    ServiceLogo(website: nil, name: connector.name).frame(width: 46, height: 46)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                        Text(line).font(.subheadline).foregroundStyle(warns ? Palette.warning : Palette.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(PageRowPressStyle())
            trailing
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var warns: Bool { attempt == .failed || state == .signedOut || state == .needsKey || state == .gone }

    private var line: String {
        switch attempt {
        case .connecting: "Connecting…"
        case .failed: "Couldn't connect \(title). Nothing changed."
        case nil: ConnectionLine.rowText(connector, agent: agentName)
        }
    }

    @ViewBuilder private var trailing: some View {
        if attempt == .connecting {
            ThinkingOrb(size: 18, color: Palette.secondary).frame(width: 60)
        } else if attempt == .failed {
            FixPill(label: "Try again", busy: offline) { actions.fix(connector) }
        } else if let pill = state.pill {
            FixPill(label: pill, busy: offline) { actions.fix(connector) }
        } else {
            Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                .frame(width: 28, alignment: .trailing)
        }
    }
}

/// The state line of a row and of its page: the state word, then what is true of it.
enum ConnectionLine {
    static func text(_ c: KithAgentConnector, agent: String) -> String {
        let detail = c.connectionDetail(agent: agent)
        switch c.connectionState {
        case .connected: return detail.isEmpty ? "Connected" : detail
        case .other: return detail
        default: return "\(c.connectionState.word) · \(detail)"
        }
    }

    /// A row's line: the pill and colour already say the state, so only what is true of it.
    static func rowText(_ c: KithAgentConnector, agent: String) -> String {
        let detail = c.connectionDetail(agent: agent)
        return detail.isEmpty && c.connectionState == .connected ? "Connected" : detail
    }

    /// The banner's first problem: signed out, in the agent's own words.
    static func firstProblem(_ connectors: [KithAgentConnector]) -> KithAgentConnector? {
        connectors.first { $0.connectionState == .signedOut }
    }
}

/// One connection's page: its state, the fix, and Remove at the bottom.
struct AgentConnectionPage: View {
    let name: String
    let agentName: String
    let tools: AgentToolsStore
    let offline: Bool
    let actions: ConnectionActions
    let remove: (KithAgentConnector) -> Void

    var body: some View {
        if let c = tools.connectors.first(where: { $0.name == name }) {
            let title = tools.title(of: c)
            let state = c.connectionState
            let attempt = tools.attempts[c.name]
            InnerPage(title, back: agentName, thing: true) {
                ServiceLogo(website: nil, name: c.name).frame(width: 64, height: 64)
            } context: {
                PageContextLine(ConnectionLine.text(c, agent: agentName))
            } content: {
                if state.pill != nil || attempt != nil {
                    PageGrid {
                        PageRow(title: attempt == .connecting ? "Connecting…" : attempt == .failed ? "Try again" : state.pill ?? "",
                                subtitle: "", trailing: attempt == .connecting ? .busy : .none, dimmed: offline,
                                open: offline || attempt == .connecting ? nil : { actions.fix(c) }) {
                            TileIcon(systemName: "arrow.clockwise")
                        }
                    }
                }
                if attempt == .failed { PageErrorLine("Couldn't connect \(title). Nothing changed.") }
                if c.isGranted {
                    PageEndButton("Remove from \(agentName)", role: .destructive) { remove(c) }
                        .disabled(offline || tools.busy.contains(c.name))
                        .opacity(offline ? 0.4 : 1)
                }
            }
        } else {
            InnerPage(name.capitalisedFirst, back: agentName) {
                EmptyView()
            } context: {
                EmptyView()
            } content: {
                PageEmptyLine("\(agentName) doesn't have this connection any more.")
            }
        }
    }
}
