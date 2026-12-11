import KithKit
import SwiftUI

/// Settings → Backups: the order Kith moves a bot's turns to when its own account runs out of usage, and which
/// entries are out until when. Read-only on the phone: the order is edited on the computer, where logging in
/// happens too (Kith → Settings → Usage). One row per online computer; it pushes that computer's `BackupsComputerSection`.
public struct BackupsStatusSection: View {
    @Environment(AccountStore.self) private var accounts
    let open: (BotStore) -> Void

    public init(open: @escaping (BotStore) -> Void) { self.open = open }

    public var body: some View {
        // Backups are the owner's: an invited person's computer has none to show.
        let online = accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }.filter { $0.connection == .online }
        PageGrid {
            ForEach(online, id: \.computer.id) { store in
                PageRow(title: online.count > 1 ? "Backups on \(store.hostName)" : "Backups", subtitle: "Where turns go when the main account runs out",
                        trailing: .chevron, open: { open(store) }) { TileIcon(systemName: "arrow.triangle.2.circlepath") }
            }
        }
    }
}

/// One computer's backups as a page of their own, for a host that opens it from its own row.
/// `goBack` is for a host that shows the page by its own state rather than a navigation push; nil dismisses.
public struct BackupsComputerSection: View {
    let store: BotStore
    let back: String?
    let goBack: (() -> Void)?

    public init(store: BotStore, back: String? = nil, goBack: (() -> Void)? = nil) {
        self.store = store
        self.back = back
        self.goBack = goBack
    }

    public var body: some View {
        InnerPage("Backups", back: back) {
            TileIcon(systemName: "arrow.triangle.2.circlepath").frame(width: 36, height: 36)
        } context: {
            PageContextLine(store.hostName)
        } content: {
            BackupsSections(store: store)
        }
        .onBack { goBack?() }
        .environment(\.cardStyle, .outlined)
    }
}

/// The main account turns start on, then the backups in order: the sections the accounts page ends with.
struct BackupsSections: View {
    let store: BotStore
    @State private var phase: Phase = .loading

    private enum Phase {
        case loading
        case loaded(Backups)
        case failed
        /// A host from before the call: nothing to show.
        case unsupported
    }

    var body: some View {
        Group {
            switch phase {
            case .loading:
                PageSkeleton(rows: 2)
            case .unsupported:
                EmptyView()
            case .failed:
                PageErrorLine("Couldn't read the backups.") { Task { await load() } }
            case .loaded(let backups):
                PageSection("Main account") {
                    MainAccountRows(backups: backups)
                }
                PageSection("Backups") {
                    if backups.global.isEmpty {
                        PageEmptyLine("No backups. Add one on the computer.")
                    } else {
                        PageGrid {
                            ForEach(Array(backups.global.enumerated()), id: \.element) { index, id in
                                BackupRow(index: index + 1, entry: backups.entry(id))
                            }
                        }
                    }
                }
                PageFooter("Change these on \(store.hostName).")
            }
        }
        .task(id: store.computer.id) { await load() }
    }

    private func load() async {
        #if DEBUG
        if let demo = DemoHarness.backups { phase = .loaded(demo); return }
        #endif
        phase = .loading
        do {
            phase = .loaded(try await store.ready().backups())
        } catch {
            phase = error.localizedDescription.lowercased().contains("unknown method") ? .unsupported : .failed
        }
    }
}

/// The account turns start on, above the chain: the computer's, then each agent that has one of its own.
private struct MainAccountRows: View {
    let backups: Backups

    var body: some View {
        let entry = backups.mainGlobal.map { backups.entry($0) }
        PageGrid {
            PageRow(title: backups.mainGlobal.map(AccountWords.name) ?? "Default login",
                    subtitle: entry.map { "\(AccountWords.sentence($0.state())) · the computer's own" } ?? "The computer's own",
                    warning: entry.map { !$0.ready } ?? false) { TileIcon(systemName: "person.crop.circle") }
            ForEach(backups.ownMains, id: \.agent) { own in
                VStack(alignment: .leading, spacing: 4) {
                    PageRow(title: AccountWords.name(own.main.id), subtitle: "\(own.agent) · \(AccountWords.sentence(own.main.state))", warning: !own.main.ready) {
                        TileIcon(systemName: "person.crop.circle")
                    }
                    if !own.main.ready, let fix = own.main.fix { FixLine(fix: fix) }
                }
            }
        }
    }
}

private struct BackupRow: View {
    let index: Int
    let entry: BackupEntry

    var body: some View {
        let out = entry.isOut()
        VStack(alignment: .leading, spacing: 4) {
            PageRow(title: AccountWords.name(entry.id), subtitle: AccountWords.sentence(entry.state()), warning: out || !entry.ready) {
                TileIcon(systemName: index <= 50 ? "\(index).circle" : "circle")
            }
            if !entry.ready, !out, let fix = entry.fix { FixLine(fix: fix) }
        }
    }
}

/// The one command that makes an account ready, run in the computer's terminal.
struct FixLine: View {
    let fix: String

    var body: some View {
        Text("On the computer: \(fix)")
            .font(.footnote.monospaced())
            .foregroundStyle(Palette.secondary)
            .textSelection(.enabled)
            .padding(.horizontal, 12)
    }
}
