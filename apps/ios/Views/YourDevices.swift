import KithKit
import KithUI
import SwiftUI

/// What the Computers page counts under its title.
struct ComputerCounts: Equatable {
    var macs = 0
    var phones = 0

    /// "2 Macs · 3 phones and browsers"; a part with none is left out.
    var line: String {
        var parts: [String] = []
        if macs > 0 { parts.append(macs == 1 ? "1 Mac" : "\(macs) Macs") }
        if phones > 0 { parts.append(phones == 1 ? "1 phone or browser" : "\(phones) phones and browsers") }
        return parts.joined(separator: " · ")
    }
}

/// Computers › Macs, and Phones and browsers: every computer this iPhone can use or ask for (paired here and in the
/// account, merged by computer ID), the way to add one, and the devices signed in to the account, each with Revoke but this iPhone. It owns the
/// computer page, the quick actions' destinations and the forget, revoke and remove-copy dialogs.
struct YourDevicesSection: View {
    /// Whether the account is signed in; local pairing shows only Macs.
    let signedIn: Bool
    @Binding var counts: ComputerCounts
    /// The Macs section's title: "Macs" on the Computers page, "Computers" on You.
    var title = "Macs"
    /// You shows only the Macs; the Computers page also lists the phones and browsers.
    var showsPhones = true
    /// The Computers page opens Add a Mac from the "+" in its bar: it passes the flag, and the section drops its own row.
    var addTrigger: Binding<Bool>?
    @Environment(AppStore.self) private var app
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismissModal) private var dismissModal
    @AppStorage("hiddenComputers") private var hiddenComputers = ""
    @State private var pairing = false
    @State private var confirmForget: Computer?
    @State private var confirmRevoke: CloudComputer?
    @State private var access: AccessTarget?
    @State private var confirmRemoveCopy: CloudComputer?
    @State private var newChat: VoiceTarget?
    @State private var coloring: ComputerID?
    /// The computer whose page is pushed (computer ID), and the one whose Voice chat page is.
    @State private var computerPage: ComputerID?
    @State private var voicePage: ComputerID?
    @State private var devices: [CloudDevice] = []
    @State private var confirmRevokeDevice: CloudDevice?
    /// Devices whose revoke is in flight, so a second tap sends nothing.
    @State private var revokingDevices: Set<String> = []
    @State private var revokeFailed = false

    /// What the pages pushed from here name in their Back: You's section is titled "Computers", the Computers page's is "Macs".
    private var parent: String { title == "Macs" ? "Computers" : "You" }

    var body: some View {
        let selection = ComputerSelection(all: accounts.computers.map(\.id), hidden: hiddenComputers)
        VStack(alignment: .leading, spacing: 28) {
            PageSection(title) {
                PageGrid {
                    ForEach(accounts.computers) { computer in
                        if let store = accounts.store(for: computer.id) {
                            ComputerRow(store: store, hidden: !selection.shown.contains(computer.id),
                                        open: accounts.role(for: computer.id) == .member ? nil : { computerPage = computer.id },
                                        menu: { menu(store, computer: computer, shown: selection.shown.contains(computer.id)) })
                        }
                    }
                    ForEach(accountOnly) { computer in
                        if accounts.isOlderCopy(computer) {
                            PageRow(title: computer.name, subtitle: olderCopyLine(computer), trailing: .pill("Remove", action: {}),
                                    open: { confirmRemoveCopy = computer }) { TileIcon(systemName: "display").opacity(0.5) }
                        } else {
                            let ticket = accounts.pendingAccess[computer.computerId]
                            PageRow(title: computer.name, subtitle: accountLine(computer, ticket: ticket),
                                    trailing: ticket != nil ? .pill("Code", action: {}) : computer.access == .granted ? .pill("Revoke", action: {}) : .pill("Ask", action: {}),
                                    open: { if ticket == nil, computer.access == .granted { confirmRevoke = computer } else { access = AccessTarget(computer: computer) } }) {
                                TileIcon(systemName: "display").opacity(0.5)
                            }
                        }
                    }
                    if addTrigger == nil {
                        PageRow(title: "Add a computer", subtitle: "Scan or paste its link", open: { pairing = true }) {
                            TileIcon(systemName: "plus")
                        }
                    }
                }
            }
            // Hidden when only this iPhone is listed: it has nothing to revoke.
            if showsPhones, signedIn, devices.contains(where: { !isThisPhone($0) }) {
                PageSection("Phones and browsers") {
                    PageGrid {
                        ForEach(devices, id: \.deviceId) { device in
                            let mine = isThisPhone(device)
                            PageRow(title: deviceName(device), subtitle: deviceLine(device),
                                    trailing: mine ? .none : .pill("Revoke", action: {}),
                                    open: mine ? nil : { confirmRevokeDevice = device }) { TileIcon(systemName: Self.icon(device)) }
                        }
                    }
                    if revokeFailed {
                        Text("Couldn't revoke. Try again").font(.footnote).foregroundStyle(Palette.warning).padding(.horizontal, 4)
                    }
                }
            }
        }
        .task(id: signedIn) { if showsPhones { await loadDevices() } }
        .machineHealthPolling(every: .seconds(60)) { await accounts.refreshMachineHealth() }
        .onChange(of: macCount, initial: true) { _, _ in counts = ComputerCounts(macs: macCount, phones: signedIn ? devices.count : 0) }
        .onChange(of: devices.count) { _, n in counts = ComputerCounts(macs: macCount, phones: signedIn ? n : 0) }
        .navigationDestination(item: $computerPage) { id in ComputerPageDestination(id: id, back: parent) }
        #if DEBUG
        // The one-Mac demos open that Mac's page: the online Mac, the offline one (the Air) or the one that turned the phone away.
        .task {
            let order = accounts.computers.map(\.id)
            switch DemoScreens.name {
            case "computer-one", "computer-one-bottom", "computer-busy", "you-computer": computerPage = order.first
            case "computer-offline": computerPage = order.dropFirst().first
            case "computer-denied": computerPage = order.dropFirst(2).first
            default: break
            }
        }
        #endif
        .navigationDestination(item: $voicePage) { id in
            if let store = accounts.store(for: id) { VoiceChatSettingsView(pushed: true, back: parent).environment(store) }
        }
        .kithSheet(isPresented: addTrigger ?? $pairing) { AddMacSheet() }
        .kithSheet(item: $newChat) { target in NewChatSheet(store: target.store).environment(accounts) }
        .kithSheet(item: $access) { target in
            AccessRequestView(computer: target.computer, pending: accounts.pendingAccess[target.id] != nil)
        }
        .kithOverlay(isPresented: Binding(get: { coloring != nil }, set: { if !$0 { coloring = nil } })) { close in
            ZStack {
                Color.black.opacity(0.35).ignoresSafeArea().onTapGesture(perform: close)
                if let id = coloring, let computer = accounts.computers.first(where: { $0.id == id }) {
                    SwatchPanel(selected: computer.color) { color in
                        close()
                        accounts.setColor(id, color)
                    }
                    .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
                    .shadow(color: .black.opacity(0.25), radius: 24, y: 10)
                }
            }
            .accessibilityAddTraits(.isModal)
        }
        .kithDialog("Remove the older \(confirmRemoveCopy?.name ?? "computer")?", isPresented: Binding(
            get: { confirmRemoveCopy != nil }, set: { if !$0 { confirmRemoveCopy = nil } }
        ), message: "It's this computer under an earlier identity and can't be reached anymore. Removing it only cleans up your account.") {
            guard let copy = confirmRemoveCopy else { return [] }
            return [DialogAction("Remove", destructive: true) { Task { await accounts.removeFromAccount(copy.computerId) } }]
        }
        .kithDialog("Remove \(confirmForget?.name ?? "computer")?",
                      isPresented: Binding(get: { confirmForget != nil }, set: { if !$0 { confirmForget = nil } }),
                      message: "Its bots and conversations stay on that computer. You can pair again any time.") {
            [DialogAction("Remove", destructive: true) {
                if let c = confirmForget { accounts.forget(c.id) }
            }]
        }
        .kithDialog("Revoke \(confirmRevokeDevice.map(deviceName) ?? "this device")?",
                      isPresented: Binding(get: { confirmRevokeDevice != nil }, set: { if !$0 { confirmRevokeDevice = nil } }),
                      message: "It loses access to all your Macs right away and has to sign in again.") {
            [DialogAction("Revoke", destructive: true) {
                if let d = confirmRevokeDevice { Task { await revokeDevice(d) } }
            }]
        }
        .kithDialog("Revoke this iPhone's access to \(confirmRevoke?.name ?? "the computer")?",
                      isPresented: Binding(get: { confirmRevoke != nil }, set: { if !$0 { confirmRevoke = nil } }),
                      message: "You can ask for access again; the computer will show a new code to confirm.") {
            [DialogAction("Revoke", destructive: true) {
                if let c = confirmRevoke { Task { await app.revokeAccess(c.computerId) } }
            }]
        }
    }

    private var macCount: Int { accounts.computers.count + accountOnly.count }

    /// The account's devices without the revoked ones; a failing read leaves the section out rather than showing an error.
    private func loadDevices() async {
        #if DEBUG
        if DemoScreens.isComputers { devices = Self.demoDevices; return }
        #endif
        guard signedIn, let cloud = app.cloud else { devices = []; return }
        if let list = try? await cloud.devices() { devices = list.filter { $0.revoked != true } }
    }

    /// Ends the device's access on every computer and drops it from the list; one call per device however often Revoke is tapped.
    private func revokeDevice(_ device: CloudDevice) async {
        guard !isThisPhone(device), revokingDevices.insert(device.deviceId).inserted else { return }
        defer { revokingDevices.remove(device.deviceId) }
        revokeFailed = false
        #if DEBUG
        if DemoScreens.isComputers { devices.removeAll { $0.deviceId == device.deviceId }; return }
        #endif
        guard let cloud = app.cloud else { revokeFailed = true; return }
        do {
            try await cloud.revokeDevice(device.deviceId)
            devices.removeAll { $0.deviceId == device.deviceId }
        } catch { revokeFailed = true }
    }

    /// A device with no name reads "Phone" (or "Browser" for a web one).
    private func deviceName(_ device: CloudDevice) -> String {
        let name = device.name.trimmingCharacters(in: .whitespaces)
        return name.isEmpty ? (device.platform == "web" ? "Browser" : "Phone") : name
    }

    private func isThisPhone(_ device: CloudDevice) -> Bool {
        #if DEBUG
        if DemoScreens.isComputers { return device.deviceId == "d1" }
        #endif
        return (try? DeviceIdentity.load(context: accounts.storage))?.publicKey == device.deviceKey
    }

    #if DEBUG
    private static var demoDevices: [CloudDevice] {
        // d1 reads "This iPhone · Now"; the others are days back, so light and dark shots match.
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        return [
            CloudDevice(deviceId: "d1", deviceKey: "k1", name: "iPhone", platform: "ios", lastUsedAt: now),
            CloudDevice(deviceId: "d2", deviceKey: "k2", name: "iPad", platform: "ios", lastUsedAt: now - 86_400_000),
            CloudDevice(deviceId: "d3", deviceKey: "k3", name: "Safari on Studio Mac", platform: "web", lastUsedAt: now - 3 * 86_400_000),
        ]
    }
    #endif

    private func deviceLine(_ device: CloudDevice) -> String {
        if isThisPhone(device) { return "This iPhone · Now" }
        return device.lastUsedAt.map { "Seen \(RelativeTime.day(Date(milliseconds: $0)).replacing("Yesterday", with: "yesterday"))" } ?? ""
    }

    private static func icon(_ device: CloudDevice) -> String {
        switch device.platform {
        case "web": "globe"
        case "macos": "laptopcomputer"
        case "windows", "linux": "desktopcomputer"
        default: "iphone"
        }
    }

    /// The long-press actions of a Mac row; its page is the tap.
    private func menu(_ store: BotStore, computer: Computer, shown: Bool) -> [MenuItem] {
        let id = computer.id
        let member = accounts.role(for: id) == .member
        var items: [MenuItem] = []
        let toggle = MenuItem(shown ? "Hide from Chat" : "Show in Chat", icon: shown ? "eye.slash" : "eye") {
            withAnimation(Motion.layout) { hiddenComputers = ComputerSelection(all: accounts.computers.map(\.id), hidden: hiddenComputers).toggling(id) }
        }
        if member {
            if store.connection == .online { items.append(MenuItem("New chat", icon: "square.and.pencil") { newChat = VoiceTarget(store: store) }) }
            items.append(toggle)
        } else {
            items.append(MenuItem("Colour", icon: "paintpalette") { coloring = id })
            if store.connection == .online {
                items.append(MenuItem("Voice chat", icon: "waveform") { voicePage = id })
                if store.screen != nil { items.append(MenuItem("Show screen", icon: "display") { closeSheets { store.screenRequest = ScreenRequest() } }) }
            }
            items.append(toggle)
            if let cloud = cloudComputer(id), cloud.access == .granted {
                items.append(MenuItem("Revoke this iPhone's access", icon: "lock.slash", destructive: true, divider: true) { confirmRevoke = cloud })
            }
        }
        items.append(MenuItem("Remove", icon: "trash", destructive: true, divider: true) { confirmForget = computer })
        return items
    }

    private func olderCopyLine(_ computer: CloudComputer) -> String {
        let seen = computer.lastSeenAt.map { " · last seen \(RelativeTime.day(Date(milliseconds: $0)))" } ?? ""
        return "Older copy of this computer\(seen)"
    }

    private func accountLine(_ computer: CloudComputer, ticket: AccessTicket?) -> String {
        let online = computer.isOnline ? "Online" : "Offline"
        if let ticket { return "Waiting for OK on the computer · \(ticket.code)" }
        return switch computer.access {
        case .granted: "Approved for an earlier install of Kith. Revoke it, then ask again."
        case .pending: "\(online) · A request is waiting"
        // none (also what a word this version doesn't know reads as) or no device: not access.
        case .noAccess, nil: "\(online) · No access yet"
        }
    }

    private struct VoiceTarget: Identifiable {
        let store: BotStore
        let id: String

        @MainActor init(store: BotStore) {
            self.store = store
            id = store.computer.id
        }
    }

    private struct AccessTarget: Identifiable {
        let computer: CloudComputer
        var id: ComputerID { computer.computerId }
    }

    private func cloudComputer(_ id: ComputerID) -> CloudComputer? {
        accounts.cloudComputers.first { $0.computerId == id }
    }

    /// Account computers this iPhone isn't set up for yet.
    private var accountOnly: [CloudComputer] {
        accounts.cloudComputers.filter { c in !accounts.computers.contains { $0.id == c.computerId } }
    }

    /// This screen is a sheet of its own or inside Settings; the marketplace and screen open over the app,
    /// once that sheet has slid away.
    private func closeSheets(then open: @escaping @MainActor () -> Void) {
        dismissModal()
        Task {
            try? await Task.sleep(for: .milliseconds(450))
            open()
        }
    }
}

/// One computer's page, pushed from a device row or from a problem card's Details.
struct ComputerPageDestination: View {
    let id: ComputerID
    var back = "Computers"
    @Environment(AccountStore.self) private var accounts
    @Environment(\.dismiss) private var pop
    @Environment(\.dismissModal) private var dismissModal

    var body: some View {
        if let store = accounts.store(for: id) {
            ComputerPage(store: store, revokeTarget: revokeTarget(store),
                         openScreen: { closeSheets { store.screenRequest = ScreenRequest() } }, back: back)
        } else {
            // Revoked or removed from here: nothing is left to show, so the page steps back.
            Color.clear.onAppear { pop() }
        }
    }

    /// The account's record of this Mac when this iPhone's access to it can be revoked.
    private func revokeTarget(_ store: BotStore) -> CloudComputer? {
        #if DEBUG
        // The demo account has no cloud list: the one-Mac shots still show the Revoke button.
        if DemoScreens.isComputerPage { return CloudComputer(computerId: id, name: store.hostName, signKey: "", access: .granted) }
        #endif
        return accounts.cloudComputers.first { $0.computerId == id && $0.access == .granted }
    }

    /// The screen viewer is presented from the app's root, so the sheet this page sits in slides away first.
    private func closeSheets(then open: @escaping @MainActor () -> Void) {
        dismissModal()
        Task {
            try? await Task.sleep(for: .milliseconds(450))
            open()
        }
    }
}

/// A Mac this iPhone can use, as a page-kit row: name, state on the second line (a problem in the warning colour).
/// Tap opens `open` (the Mac's page); long-press shows `menu`. Reusable wherever a Mac is listed.
struct ComputerRow: View {
    let store: BotStore
    var hidden = false
    /// Nil for a computer joined by invite: it has no page to open.
    var open: (() -> Void)?
    var menu: (() -> [MenuItem])?
    @Environment(AccountStore.self) private var accounts

    var body: some View {
        PageRow(title: store.hostName, subtitle: subtitle, trailing: open == nil ? .none : .chevron, warning: isWarning, dot: dot, open: open) {
            TileIcon(systemName: "display")
        }
        .contextActions { menu?() ?? [] }
    }

    /// The connection problem, if any; health problems are the status words below, not a reason to hide the agent count.
    private var connectionKind: ComputerProblem.Kind? {
        ComputerProblem.list(store: store, isStale: accounts.isStale(store.computer.id), hasPage: open != nil).first { !$0.isHealth }?.kind
    }

    private var problem: Bool { connectionKind != nil }

    /// Busy or low on space, only for a Mac this phone owns and can reach; an older host says nothing.
    private var health: MachineHealth.RowStatus? {
        guard open != nil, store.connection == .online, store.mismatch == nil, !accounts.isStale(store.computer.id) else { return nil }
        return MachineHealth.rowStatus(store.machineHealth)
    }

    /// Offline is not a fault, so it stays grey; only a Mac that cannot be reached or signed in is a warning.
    private var isWarning: Bool {
        if let kind = connectionKind {
            if case .offline = kind { return false }
            return true
        }
        return health?.warning == true
    }

    /// Green when it answers, amber when it needs a look (out of reach, turned the phone away, busy with held runs or low on space),
    /// grey when it is off or still connecting.
    private var dot: PageStatusDot {
        if let kind = connectionKind {
            if case .offline = kind { return .off }
            return .attention
        }
        if store.connection == .online { return health?.warning == true ? .attention : .ok }
        return .off
    }

    /// "Online · 6 agents", "Busy · 3 waiting" in place of it while the Mac is strained (board v5), or why the Mac is out of reach;
    /// a member says so, and a hidden Mac says it too.
    private var subtitle: String {
        var line = accounts.statusText(store)
        if !problem, store.connection == .online {
            if let health {
                line = health.text
            } else {
                let count = store.roster.count
                line += " · \(count) agent\(count == 1 ? "" : "s")"
            }
        }
        if accounts.role(for: store.computer.id) == .member { line = "\(accounts.access(for: store.computer.id).title) · " + line }
        if hidden { line += " · Hidden" }
        return line
    }
}
