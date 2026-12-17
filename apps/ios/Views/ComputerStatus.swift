import KithKit
import KithUI
import SwiftUI

extension BotStore {
    /// One short line for a computer's connection, used next to its name.
    var statusText: String {
        switch connection {
        case .online where mismatch != nil: "Needs update"
        case .online: "Online"
        case .connecting: "Connecting…"
        case let .computerOffline(lastSeen): lastSeen.map { "Offline · seen \(RelativeTime.day($0).lowercasedYesterday)" } ?? "Offline"
        case .offline: "Can't reach"
        case let .unauthorized(message): message
        case .unpaired: "Not paired"
        }
    }
}

extension AccountStore {
    /// A computer's status line; one that's offline while its new identity is around says so.
    func statusText(_ store: BotStore) -> String {
        if case .unauthorized = store.connection { return store.statusText }
        return isStale(store.computer.id) ? "Older copy of this computer · \(store.statusText)" : store.statusText
    }
}

/// How the phone reaches a computer right now: a subtle icon, direct Wi-Fi/LAN or the encrypted relay.
struct RouteIcon: View {
    let route: HostRoute?

    var body: some View {
        switch route {
        case .direct:
            Image(systemName: "wifi").accessibilityLabel("Wi-Fi or Tailscale")
        case .relay:
            Image(systemName: "cloud").accessibilityLabel("Through Cloudflare")
        case nil:
            EmptyView()
        }
    }
}

/// A computer in its own colour: a rounded square with a white display, as in the Computers list.
struct ComputerTile: View {
    let computer: Computer?
    let size: CGFloat

    init(_ computer: Computer?, size: CGFloat = 30) {
        self.computer = computer
        self.size = size
    }

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.27, style: .continuous)
            .fill(computer?.color.map(AvatarPalette.color) ?? Palette.bubbleAgent)
            .frame(width: size, height: size)
            .overlay {
                Image(systemName: "display")
                    .font(.system(size: size * 0.5, weight: .medium))
                    .foregroundStyle(computer?.color == nil ? Palette.text : .white)
            }
            .accessibilityHidden(true)
    }
}

/// One Mac's page (board v5, "One Mac"): the thing header and its state, the two pills, any problem as an alert,
/// then what the Mac is doing right now (or who is waiting while it is off) and this iPhone's settings for it.
/// Reconnect, Rename (owner, with a cloud record), Move up and down and Remove sit in the ••• menu; the red end button revokes this iPhone's access.
struct ComputerPage: View {
    let store: BotStore
    /// Set when this iPhone's access to the computer can be revoked.
    let revokeTarget: CloudComputer?
    let openScreen: () -> Void
    /// The page it was pushed from: the Computers page, or You when You's own Computers section pushed it.
    var back = "Computers"
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismiss) private var pop
    @AppStorage("hiddenComputers") private var hiddenComputers = ""
    @State private var voice = false
    @State private var confirmRemove = false
    @State private var pairing = false
    @State private var renaming = false
    @State private var newName = ""
    /// Why the last rename failed; shown in the alert when it reopens.
    @State private var renameError: String?
    /// One call per Save: the alert closes on tap, and a second tap on a reopened one waits for this to end.
    @State private var renameBusy = false
    /// Whether the first read of the Mac's health has finished: until then "Right now" is a skeleton.
    @State private var polled = false

    private var id: ComputerID { store.computer.id }
    private var online: Bool { store.connection == .online }
    private var owned: Bool { accounts.role(for: id) != .member }
    private var stale: Bool { accounts.isStale(id) }
    private var index: Int? { accounts.computers.firstIndex { $0.id == id } }
    private var problems: [ComputerProblem] { ComputerProblem.list(store: store, isStale: stale, hasPage: true) }
    private var agents: [Bot] { store.roster.filter { !$0.isGroup } }

    /// "Online", "Busy · 3 waiting" or why the Mac is out of reach, with the dot that goes with it.
    private var status: (text: String, dot: PageStatusDot) {
        switch store.connection {
        case .online where store.mismatch != nil: return ("Needs update", .attention)
        case .online:
            if owned, !stale, let busy = MachineHealth.rowStatus(store.machineHealth) { return (busy.text, .attention) }
            return ("Online", .ok)
        case .connecting, .computerOffline: return (accounts.statusText(store), .off)
        case .offline, .unauthorized, .unpaired: return (accounts.statusText(store), .attention)
        }
    }

    var body: some View {
        #if DEBUG
        ScrollViewReader { proxy in
            built().task {
                // The scrolled shot: This iPhone's settings and Revoke, below the first screen.
                if DemoScreens.name == "computer-one-bottom" {
                    try? await Task.sleep(for: .seconds(1.5))
                    proxy.scrollTo("revoke", anchor: .bottom)
                }
                // Menus can't be opened by a launch argument, so this shot opens the Rename alert itself.
                if DemoScreens.name == "computer-rename" {
                    try? await Task.sleep(for: .seconds(1.5))
                    newName = store.hostName
                    renaming = true
                }
            }
        }
        #else
        built()
        #endif
    }

    /// Built apart from `body` because the alert and the pills are only there when the Mac needs or can do them.
    private func built() -> some View {
        let selection = ComputerSelection(all: accounts.computers.map(\.id), hidden: hiddenComputers)
        var page = InnerPage(store.hostName, back: back, thing: true) {
            ComputerTile(store.computer, size: 64)
        } context: {
            PageStatus(status.text, dot: status.dot)
        } content: {
            if showsRightNow { rightNow }
            if showsRightNow { PlansSection(store: store) }
            if showsOnIt { onIt }
            PageSection("On this iPhone") {
                PageGrid {
                    SettingToggleRow("Show in Chat", icon: "bubble.left.and.bubble.right", isOn: Binding(
                        get: { selection.shown.contains(id) },
                        set: { _ in withAnimation(Motion.layout) { hiddenComputers = selection.toggling(id) } }))
                    SettingMenuRow("Colour", icon: "paintpalette", selection: colour, options: colourOptions)
                    if !stale {
                        SettingMenuRow("Route", icon: "wifi", selection: route,
                                       options: ConnectionRoute.allCases.map { ($0, $0.shortTitle) })
                    }
                }
            }
            if case .unauthorized = store.connection {
                // The Mac already shut this iPhone out, so there is no access left to revoke.
                PageEndButton("Remove \(store.hostName)", role: .destructive,
                              confirm: (title: "Remove \(store.hostName)?",
                                        message: "Its bots and conversations stay on that computer. You can pair again any time.",
                                        action: "Remove")) {
                    accounts.forget(id)
                    pop()
                }
                .id("remove")
            } else if let revokeTarget {
                PageEndButton("Revoke this iPhone's access", role: .destructive,
                              confirm: (title: "Revoke this iPhone's access?",
                                        message: "\(store.hostName)'s agents leave this iPhone. You can ask for access again.",
                                        action: "Revoke")) {
                    Task { await app.revokeAccess(revokeTarget.computerId) }
                }
                .id("revoke")
            }
        }
        if !problems.isEmpty {
            page = page.alert {
                VStack(spacing: 10) {
                    ForEach(Array(problems.enumerated()), id: \.offset) { _, problem in
                        MacProblemAlert(problem: problem, agents: agents.count,
                                        reconnect: { store.restartStream() }, pairAgain: { pairing = true })
                    }
                }
            }
        }
        if online, owned, !stale {
            page = page.actions { pills }
        }
        return page
            .menu { menuItems }
            .machineHealthPolling(every: .seconds(5)) {
                if owned { await store.refreshMachineHealth() }
                polled = true
            }
            .alert("Rename \(store.hostName)", isPresented: $renaming) {
                TextField("Name", text: $newName)
                Button("Save") { save() }.disabled(!canSave)
                Button("Cancel", role: .cancel) {}
            } message: {
                if let renameError { Text("Couldn't rename: \(renameError)") }
            }
            .navigationDestination(isPresented: $voice) { VoiceChatSettingsView(pushed: true, back: store.hostName).environment(store) }
            .kithSheet(isPresented: $pairing) { AddMacSheet() }
            .kithDialog("Remove \(store.hostName)?", isPresented: $confirmRemove,
                        message: "Its bots and conversations stay on that computer. You can pair again any time.") {
                [DialogAction("Remove", destructive: true) {
                    accounts.forget(id)
                    pop()
                }]
            }
    }

    // MARK: header

    @ViewBuilder private var pills: some View {
        if store.screen != nil {
            PagePillPair(primary: .init("Show screen", systemImage: "display", action: openScreen),
                         secondary: .init("Voice chat", systemImage: "waveform") { voice = true })
        } else {
            PagePill(title: "Voice chat", systemImage: "waveform") { voice = true }
        }
    }

    @ViewBuilder private var menuItems: some View {
        if !stale { Button("Reconnect", systemImage: "arrow.clockwise") { store.restartStream() } }
        if canRename {
            Button("Rename", systemImage: "pencil") { renameError = nil; newName = store.hostName; renaming = true }
        }
        if let index, accounts.computers.count > 1 {
            if index > 0 {
                Button("Move up", systemImage: "chevron.up") {
                    withAnimation(Motion.layout) { accounts.move(id, to: accounts.computers[index - 1].id) }
                }
            }
            if index < accounts.computers.count - 1 {
                Button("Move down", systemImage: "chevron.down") {
                    withAnimation(Motion.layout) { accounts.move(id, to: accounts.computers[index + 1].id) }
                }
            }
        }
        Button(stale ? "Remove this older copy" : "Remove", systemImage: "trash", role: .destructive) { confirmRemove = true }
    }

    /// Only the owner may (the cloud refuses anyone else), and only a computer the cloud holds: one paired by QR alone
    /// has nothing there to rename. The cloud call needs no live Mac, so offline is fine.
    private var canRename: Bool {
        guard owned, !stale else { return false }
        #if DEBUG
        if DemoScreens.isComputerPage { return true }
        #endif
        return accounts.cloudComputers.contains { $0.computerId == id }
    }

    private var trimmedName: String { newName.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var canSave: Bool { !trimmedName.isEmpty && trimmedName != store.hostName && !renameBusy }

    private func save() {
        guard canSave else { return }
        let name = trimmedName
        renameBusy = true
        Task {
            let failure = await accounts.rename(id, to: name)
            renameBusy = false
            if let failure {
                // Reopened with the typed name and the reason, so nothing has to be typed again.
                renameError = failure
                newName = name
                renaming = true
            }
        }
    }

    // MARK: sections

    /// Owner only, and only while the Mac answers: an offline Mac's numbers would be old.
    private var showsRightNow: Bool { owned && online && store.mismatch == nil && !stale }

    /// While the Mac is off, the agents that wait for it.
    private var showsOnIt: Bool {
        guard store.mismatch == nil, !stale, !agents.isEmpty else { return false }
        if case .computerOffline = store.connection { return true }
        return false
    }

    @ViewBuilder private var rightNow: some View {
        if let health = store.machineHealth {
            if MachineHealth.isUnknown(health) {
                PageSection("Right now") { PageEmptyLine("Update Kith on this Mac to see how it's doing.") }
            } else {
                PageSection("Right now", accessory: { updated }) {
                    PageGrid {
                        ForEach(Array(MachineHealth.nowRows(health).enumerated()), id: \.offset) { _, row in nowRow(row) }
                    }
                }
            }
        } else if !polled {
            PageSection("Right now") { PageSkeleton(rows: 3) }
        }
    }

    @ViewBuilder private func nowRow(_ row: MachineHealth.NowRow) -> some View {
        if let fraction = row.fraction {
            if row.title == "Memory" {
                // A Mac's memory sits above 80% when it is healthy: only memory pressure turns this one amber.
                MemoryMeterRow(row: row, fraction: fraction)
            } else {
                PageMeterRow(title: row.title, value: row.value, fraction: fraction, detail: row.detail, attention: row.strained) {
                    TileIcon(systemName: row.icon)
                }
            }
        } else if row.title == "Agents" {
            // "4 running of 4 · 3 waiting" is a sentence, so it sits under the title.
            SettingRow(row.title, subtitle: row.value, icon: row.icon) { EmptyView() }
        } else {
            SettingRow(row.title, icon: row.icon) { Text(row.value).font(.subheadline).foregroundStyle(Palette.secondary) }
        }
    }

    @ViewBuilder private var updated: some View {
        if let at = store.machineHealthAt {
            TimelineView(.periodic(from: .now, by: 1)) { context in
                PageSectionCount(text: MachineHealth.ago(max(0, Int(context.date.timeIntervalSince(at)))))
            }
        }
    }

    private var onIt: some View {
        PageSection("On it") {
            PageGrid {
                ForEach(agents, id: \.id) { bot in
                    PageRow(title: bot.name, subtitle: "") {
                        BotAvatar(portrait: CrewAvatar.asset(for: bot), id: bot.id, size: 46, showsBadge: false)
                    }
                }
            }
        }
    }

    // MARK: this iPhone's settings

    /// A Mac with no colour yet reads "Default"; picking one never goes back to it.
    private var colour: Binding<String> {
        Binding(get: { store.computer.color ?? "" }, set: { if !$0.isEmpty { accounts.setColor(id, $0) } })
    }

    private var colourOptions: [(String, String)] {
        let swatches = AvatarPalette.colors.map { ($0.id, $0.label) }
        return store.computer.color == nil ? [("", "Default")] + swatches : swatches
    }

    private var route: Binding<ConnectionRoute> {
        Binding(get: { store.computer.route ?? .automatic }, set: { accounts.setRoute(id, $0) })
    }
}

extension ConnectionRoute {
    /// The Route row's value; `title` is the long version for places with room.
    var shortTitle: String {
        switch self {
        case .automatic: "Wi-Fi first"
        case .cloudflareFirst: "Cloudflare first"
        case .directOnly: "Wi-Fi only"
        }
    }
}

private extension String {
    /// "Yesterday" starts a sentence only when it is alone; mid-line it reads "seen yesterday".
    var lowercasedYesterday: String { self == String(localized: "Yesterday") ? lowercased() : self }
}

/// `PageMeterRow` with the bar and detail amber only when the caller says so, not from 80% full.
private struct MemoryMeterRow: View {
    let row: MachineHealth.NowRow
    let fraction: Double

    var body: some View {
        let tint = row.strained ? Palette.attention : Palette.text
        HStack(spacing: 14) {
            TileIcon(systemName: row.icon).frame(width: 46, height: 46)
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(row.title).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                    Spacer(minLength: 8)
                    Text(row.value).font(.subheadline.monospacedDigit()).foregroundStyle(Palette.secondary).lineLimit(1)
                }
                GeometryReader { proxy in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Palette.line)
                        Capsule().fill(tint).frame(width: proxy.size.width * min(max(fraction, 0), 1))
                    }
                }
                .frame(height: 6)
                .padding(.top, 6)
                if let detail = row.detail {
                    Text(detail).font(.footnote).foregroundStyle(row.strained ? Palette.attention : Palette.secondary).lineLimit(1)
                        .padding(.top, 3)
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(row.title)
        .accessibilityValue([row.value, row.detail].compactMap { $0 }.joined(separator: ", "))
    }
}

/// Owner's plan usage on the One Mac page: one meter per harness account window, read the way Accounts reads them.
/// Shows nothing when the read fails or no account reports a window; a skeleton until the read answers.
private struct PlansSection: View {
    let store: BotStore
    @State private var accounts: [HarnessAccount]?
    @State private var failed = false

    var body: some View {
        // Accounts only: the provider fallback of Usage's Plans would add "No limit" rows this page never showed.
        let meters = PlanMeters(Usage(), accounts: accounts)
        Group {
            if !meters.accounts.isEmpty {
                PageSection("Plans") { PlanMeterRows(meters: meters) }
            } else if accounts == nil && !failed {
                PageSection("Plans") { PageSkeleton(rows: 2) }
            }
        }
        .task(id: store.computer.id) { await load() }
    }

    /// The demo meters stand in for the read, as on the Usage page.
    private func load() async {
        if let demo = DemoScreens.meterAccounts {
            accounts = demo
            return
        }
        guard let client = store.client else { return }
        do {
            accounts = try await client.accounts().accounts
        } catch {
            failed = true
        }
    }
}
