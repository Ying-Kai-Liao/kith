import KithKit
import SwiftUI

/// The computer's accounts page, pushed from Advanced: the computer's managed account set (which harness accounts turns
/// may use, in what order, how they are used, each agent's own list, pins and other engines). Every write answers with
/// the fresh read, which replaces what is shown. Adding an account is not here: its login runs in a terminal on the
/// computer. A host from before the `accounts` methods offers the read-only backups instead.
public struct HarnessAccountsSection: View {
    let store: BotStore
    let back: String?
    /// Where Back goes when a host shows the page by its own state rather than a push; nil dismisses.
    let goBack: (() -> Void)?
    /// Opens the backups page, which a row here pushes.
    let openBackups: () -> Void
    @State private var phase: Phase = .loading
    @State private var busy = false
    @State private var saveFailed = false
    @State private var removing: HarnessAccount?

    public init(store: BotStore, back: String? = nil, goBack: (() -> Void)? = nil, openBackups: @escaping () -> Void = {}) {
        self.store = store
        self.back = back
        self.goBack = goBack
        self.openBackups = openBackups
    }

    private enum Phase {
        case loading
        case loaded(HarnessAccounts)
        case failed
        /// A host from before the `accounts` methods.
        case unsupported
    }

    public var body: some View {
        InnerPage("Accounts", back: back) {
            TileIcon(systemName: "person.crop.circle").frame(width: 36, height: 36)
        } context: {
            PageContextLine(store.hostName)
        } content: {
            switch phase {
            case .loading:
                PageSkeleton(rows: 3)
            case .failed:
                PageErrorLine("Couldn't read the accounts.") { Task { await load() } }
            case .unsupported:
                backupsRow
            case .loaded(let accounts):
                content(accounts)
            }
        }
        .onBack { goBack?() }
        .environment(\.cardStyle, .outlined)
        .task(id: store.computer.id) { await load() }
        .kithDialog("Remove \(removing?.id ?? "this account")?", isPresented: removingBinding,
                    message: "It leaves every list and its login on the computer is removed. Add it again on the computer.") {
            [DialogAction("Remove", destructive: true) {
                if let a = removing { run { try await $0.accountRemove(id: a.id) } }
            }]
        }
    }

    /// Backups, read only here: its own page lists the main account and the order turns move down.
    private var backupsRow: some View {
        PageGrid {
            PageRow(title: "Backups", subtitle: "Where turns go when the main account runs out", trailing: .chevron, open: openBackups) {
                TileIcon(systemName: "arrow.triangle.2.circlepath")
            }
        }
    }

    private var removingBinding: Binding<Bool> {
        Binding(get: { removing != nil }, set: { if !$0 { removing = nil } })
    }

    @ViewBuilder private func content(_ accounts: HarnessAccounts) -> some View {
        let set = accounts.set
        Group {
            PageGrid {
                let options = [("spread", "Use them in turn"), ("fill", "Use one until it's full")] // pronoun-ok: about bots, agents or things
                let current = accounts.policy == "spread" ? "spread" : "fill"
                DropdownMenu {
                    options.map { option in
                        MenuItem(option.1, selected: option.0 == current) { run { try await $0.accountPolicy(option.0) } }
                    }
                } label: {
                    SettingRow("When one runs out", subtitle: options.first { $0.0 == current }?.1, icon: "arrow.triangle.2.circlepath") {
                        Image(systemName: "chevron.up.chevron.down").font(.caption2.weight(.semibold)).foregroundStyle(Palette.tertiary)
                    }
                }
                .accessibilityLabel("When one runs out")
            }
            PageGrid {
                SettingToggleRow("Other engines", subtitle: "Use their accounts too", icon: "arrow.left.arrow.right", // pronoun-ok: about bots, agents or things
                                 isOn: Binding(get: { accounts.crossHarness }, set: { v in
                                     run { try await $0.accountCrossHarness(value: v ? "on" : "off") }
                                 }))
            }
            if saveFailed { PageErrorLine("Couldn't save that.") }

            PageSection("In use") {
                if set.isEmpty {
                    PageEmptyLine("No accounts in use.")
                } else {
                    PageGrid {
                        ForEach(Array(set.enumerated()), id: \.element.id) { index, account in
                            AccountSetRow(account: account, index: index, count: set.count,
                                          move: { delta in
                                              var ids = set.map(\.id)
                                              ids.swapAt(index, index + delta)
                                              run { try await $0.accountsSet(ids: ids) }
                                          },
                                          toggleSet: { run { try await $0.accountsSet(ids: set.map(\.id).filter { $0 != account.id }) } },
                                          back: { run { try await $0.accountClear(id: account.id) } },
                                          remove: { removing = account })
                        }
                    }
                }
            }
            if !accounts.outsideSet.isEmpty {
                PageSection("Not in use") {
                    PageGrid {
                        ForEach(accounts.outsideSet) { account in
                            AccountSetRow(account: account, index: nil, count: set.count, move: { _ in },
                                          toggleSet: { run { try await $0.accountsSet(ids: set.map(\.id) + [account.id]) } },
                                          back: { run { try await $0.accountClear(id: account.id) } },
                                          remove: { removing = account })
                        }
                    }
                }
            }
            if !accounts.agentNames.isEmpty {
                PageSection("Agents") {
                    PageGrid {
                        ForEach(accounts.agentNames, id: \.self) { name in
                            if let agent = accounts.agents[name] {
                                AgentAccountsRow(name: name, agent: agent, accounts: accounts, run: run)
                            }
                        }
                    }
                }
            }
            backupsRow
            PageFooter("Add an account on the computer (Settings → Accounts, or `kith account add`).")
        }
        .disabled(busy)
    }

    private func load() async {
        #if DEBUG
        if let demo = DemoHarness.accounts { phase = .loaded(demo); return }
        #endif
        phase = .loading
        do {
            phase = .loaded(try await store.ready().accounts())
        } catch {
            phase = isUnknownMethod(error) ? .unsupported : .failed
        }
    }

    /// One write at a time: rows are disabled while it runs, and its answer is the new state.
    private func run(_ write: @escaping (HostClient) async throws -> HarnessAccounts) {
        guard !busy else { return }
        busy = true
        saveFailed = false
        Task {
            do {
                phase = .loaded(try await write(try await store.ready()))
            } catch {
                saveFailed = true
            }
            busy = false
        }
    }
}

/// One account: its name, engine and state, usage windows, and a menu of what can be done to it.
struct AccountSetRow: View {
    let account: HarnessAccount
    /// Position in the list in use, nil when it isn't in it.
    let index: Int?
    let count: Int
    let move: (Int) -> Void
    let toggleSet: () -> Void
    let back: () -> Void
    let remove: () -> Void

    /// "Claude Code · Ready · 5 h 62%": the engine, the state as a sentence, then each usage window that has a number.
    private var subtitle: String {
        let state = account.status == .signedOut ? "Signed out" : AccountWords.sentence(account.state())
        let windows = account.windows.compactMap { w in w.percent.map { "\(w.name.lowercased()) \(Int($0.rounded()))%" } }
        // The engine names an account that is not already called by it, and only while there is room: an out account says when it is back.
        let engine = AccountWords.name(account.id) == AccountWords.engine(account.harness) || account.status == .out ? [] : [AccountWords.engine(account.harness)]
        return (engine + [state] + windows).joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            SettingRow(AccountWords.name(account.id), subtitle: subtitle, icon: "person.crop.circle") {
                Menu {
                    if let index {
                        Button("Move up") { move(-1) }.disabled(index == 0)
                        Button("Move down") { move(1) }.disabled(index == count - 1)
                    }
                    Button(index == nil ? "Start using" : "Stop using", action: toggleSet)
                    if account.status == .out { Button("It's back", action: back) }
                    if account.status == .signedOut, let fix = account.fix { Button("Copy the sign-in command") { UIPasteboard.general.string = fix } }
                    Button("Remove", role: .destructive, action: remove)
                } label: {
                    Image(systemName: "ellipsis").font(.body.weight(.semibold)).foregroundStyle(Palette.secondary).frame(width: 32, height: 32)
                }
                .accessibilityLabel("More for \(account.id)")
            }
            if !account.pins.isEmpty {
                Text("Always used by " + account.pins.map { $0.only ? "\($0.agent) (only)" : $0.agent }.joined(separator: ", "))
                    .font(.footnote).foregroundStyle(Palette.secondary).padding(.horizontal, 12)
            }
        }
    }
}

/// One agent: its order, what a run would try now, its pin, own list or the computer's, and other engines.
private struct AgentAccountsRow: View {
    let name: String
    let agent: HarnessAgentAccounts
    let accounts: HarnessAccounts
    let run: (@escaping (HostClient) async throws -> HarnessAccounts) -> Void
    @State private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button { withAnimation { open.toggle() } } label: {
                SettingRow(name, subtitle: agent.allOut ? "All at their limit" : AccountWords.engine(agent.harness), icon: "person") { // pronoun-ok: about bots, agents or things
                    Image(systemName: open ? "chevron.up" : "chevron.down").font(.caption.weight(.semibold)).foregroundStyle(Palette.tertiary)
                }
            }
            .buttonStyle(PageRowPressStyle())
            if open { details.padding(.horizontal, 12) }
        }
    }

    @ViewBuilder private var details: some View {
        let ownIds = agent.own ?? []
        VStack(alignment: .leading, spacing: 8) {
            info("Order", agent.order.isEmpty ? "none" : agent.order.joined(separator: " → "))
            info("Tries now", agent.candidates.isEmpty ? "nothing" : agent.candidates.joined(separator: ", "))
            ForEach(agent.skipped, id: \.id) { s in
                info("Skipped", "\(s.id): " + (s.outUntil.map { "out until \($0.formatted(date: .omitted, time: .shortened))" } ?? s.why ?? s.status ?? ""))
            }
            info("List", agent.own == nil ? "follows the computer's" : "its own")
            HStack(spacing: 14) {
                if agent.own != nil {
                    Button("Follow the computer") { run { try await $0.accountsReset(agent: name) } }
                } else {
                    Button("Give it its own list") {
                        run { try await $0.accountsSet(agent: name, ids: accounts.set.map(\.id)) }
                    }
                }
            }
            .font(.footnote).buttonStyle(.borderless)
            if agent.own != nil {
                ForEach(Array(ownIds.enumerated()), id: \.element) { i, id in
                    HStack(spacing: 14) {
                        Text("\(i + 1) \(id)").lineLimit(1)
                        Spacer(minLength: 8)
                        Button { swap(i, i - 1) } label: { Image(systemName: "chevron.up") }.disabled(i == 0).accessibilityLabel("Move up")
                        Button { swap(i, i + 1) } label: { Image(systemName: "chevron.down") }.disabled(i == ownIds.count - 1).accessibilityLabel("Move down")
                        Button { run { try await $0.accountsSet(agent: name, ids: ownIds.filter { $0 != id }) } } label: {
                            Image(systemName: "minus.circle")
                        }
                        .accessibilityLabel("Take \(id) off its list")
                    }
                    .font(.footnote).buttonStyle(.borderless)
                }
                let addable = accounts.accounts.filter { !ownIds.contains($0.id) }
                if !addable.isEmpty {
                    Menu("Add to its list") {
                        ForEach(addable) { a in
                            Button(a.id) { run { try await $0.accountsSet(agent: name, ids: ownIds + [a.id]) } }
                        }
                    }
                    .font(.footnote)
                }
            }
            HStack(spacing: 14) {
                if let pin = agent.pin {
                    Text("Always uses \(pin.id)\(pin.only ? " (only)" : "")").font(.footnote)
                    Button("Unpin") { run { try await $0.accountUnpin(agent: name) } }
                    Button(pin.only ? "Allow fallback" : "Only this") {
                        run { try await $0.accountPin(agent: name, id: pin.id, only: !pin.only) }
                    }
                } else {
                    Menu("Pin an account") {
                        ForEach(accounts.accounts.filter { $0.harness == agent.harness }) { a in
                            Button(a.id) { run { try await $0.accountPin(agent: name, id: a.id, only: false) } }
                        }
                    }
                }
            }
            .font(.footnote).buttonStyle(.borderless)
            HStack(spacing: 14) {
                Text("Other engines: \(agent.crossHarness ? "on" : "off")").font(.footnote)
                Menu("Change") {
                    Button("On") { run { try await $0.accountCrossHarness(agent: name, value: "on") } }
                    Button("Off") { run { try await $0.accountCrossHarness(agent: name, value: "off") } }
                    Button("Follow the computer") { run { try await $0.accountCrossHarness(agent: name, value: "reset") } }
                }
                .font(.footnote)
            }
        }
    }

    private func swap(_ a: Int, _ b: Int) {
        var ids = agent.own ?? []
        guard ids.indices.contains(a), ids.indices.contains(b) else { return }
        ids.swapAt(a, b)
        run { try await $0.accountsSet(agent: name, ids: ids) }
    }

    private func info(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(label).font(.footnote).foregroundStyle(Palette.tertiary)
            Text(value).font(.footnote).foregroundStyle(Palette.secondary)
        }
    }
}
