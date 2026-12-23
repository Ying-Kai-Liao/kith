import KithKit
import SwiftUI

// The guest's screens for their own accounts (design: guest-accounts/design.md, "Ben (guest), iOS"). Copy lives in
// `OwnAccountWords`; the state each row, and the account page, shows is `OwnAccountsModel.state`.

extension OwnService: Identifiable {
    public var id: String { connector }
}

/// A service's logo at any size.
struct OwnServiceLogo: View {
    let service: OwnService
    var size: CGFloat = 46

    var body: some View {
        if service.connector == OwnService.googleDrive.connector {
            Image("GoogleDrive", bundle: .module)
                .resizable().interpolation(.high).scaledToFit()
                .frame(width: size, height: size)
                .clipShape(RoundedRectangle(cornerRadius: size * 0.22, style: .continuous))
                .accessibilityHidden(true)
        } else {
            ServiceLogo(website: service.website, name: service.name, size: size)
        }
    }
}

/// A short line at the bottom of the page that goes away by itself ("Disconnected. The sign-in is deleted.").
private struct OwnToast: ViewModifier {
    @Binding var text: String?

    func body(content: Content) -> some View {
        content
            .overlay(alignment: .bottom) {
                if let text {
                    Text(text)
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(Palette.background)
                        .padding(.horizontal, 16).padding(.vertical, 10)
                        .background(Palette.text, in: Capsule())
                        .padding(.bottom, 24)
                        .transition(.opacity)
                        .accessibilityAddTraits(.isStaticText)
                }
            }
            .animation(.easeInOut(duration: 0.2), value: text)
            .task(id: text) {
                guard text != nil else { return }
                try? await Task.sleep(for: .seconds(3))
                text = nil
            }
    }
}

public extension View {
    /// A capsule line over the bottom of the page; set the text, it clears itself.
    func ownToast(_ text: Binding<String?>) -> some View { modifier(OwnToast(text: text)) }
}

/// Keeps a page's accounts current while it is on screen: polls while a sign-in waits on Google, and reads once when the
/// app comes back to the front. It goes on the page, not on a section, which draws nothing while hidden.
private struct OwnAccountsRefresh: ViewModifier {
    let model: OwnAccountsModel?
    @Environment(\.scenePhase) private var scenePhase

    /// The model to poll, if any: a new model or a return to the front starts the count again.
    private var polling: ObjectIdentifier? {
        guard scenePhase == .active, let model, model.waitingOnGoogle else { return nil }
        return ObjectIdentifier(model)
    }

    func body(content: Content) -> some View {
        content
            .task(id: polling) {
                if polling != nil { await model?.watch() }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active { Task { await model?.load() } }
            }
    }
}

public extension View {
    func ownAccountsRefresh(_ model: OwnAccountsModel?) -> some View { modifier(OwnAccountsRefresh(model: model)) }
}

// MARK: - Agent page: "Your accounts"

/// The agent page's section. Nothing shows until Kai's switch is on for the agent (or the guest already has an account here).
public struct OwnAccountsSection: View {
    let model: OwnAccountsModel
    let agent: String
    let agentName: String
    let owner: String
    let connect: (OwnService) -> Void
    let open: (OwnService) -> Void
    let askOwner: (String) -> Void

    public init(model: OwnAccountsModel, agent: String, agentName: String, owner: String, connect: @escaping (OwnService) -> Void,
                open: @escaping (OwnService) -> Void, askOwner: @escaping (String) -> Void) {
        self.model = model
        self.agent = agent
        self.agentName = agentName
        self.owner = owner
        self.connect = connect
        self.open = open
        self.askOwner = askOwner
    }

    public var body: some View {
        if model.shows(agent: agent) {
            let states = model.services.map { ($0, model.state(agent: agent, connector: $0.connector)) }
            let off = states.contains { $0.1 == .turnedOff }
            PageSection("Your accounts") {
                PageGrid {
                    ForEach(states, id: \.0.connector) { service, state in row(service, state) }
                }
                if let error = model.error { PageErrorLine(error) }
                PageFooter(off ? OwnAccountWords.ownerDecides(owner: owner) : OwnAccountWords.agentFooter(agent: agentName))
            }
        }
    }

    @ViewBuilder private func row(_ service: OwnService, _ state: OwnAccountRowState) -> some View {
        switch state {
        case .notConnected:
            PageRow(title: service.name, subtitle: "Not connected", trailing: .pill("Connect", action: { connect(service) })) { OwnServiceLogo(service: service) }
        case .connecting:
            PageRow(title: service.name, subtitle: "Waiting for Google…", trailing: .busy) { OwnServiceLogo(service: service) }
        case .connected(let email, let using):
            OwnUseRow(service: service, email: email, isOn: using, enabled: !model.busy.contains("\(agent)/\(service.connector)"),
                      label: "Use with \(agentName)", open: { open(service) }) { on in
                Task { await model.setUse(agent: agent, connector: service.connector, on: on) }
            }
        case .signedOut:
            PageRow(title: service.name, subtitle: "Signed out at Google", trailing: .pill("Sign in", action: { connect(service) }), warning: true) { OwnServiceLogo(service: service) }
        case .turnedOff:
            PageRow(title: service.name, subtitle: "\(owner) turned this off", trailing: .pill("Ask \(owner)", action: { askOwner(OwnAccountWords.askOwnerDraft(agent: agentName, service: service.name)) })) {
                OwnServiceLogo(service: service)
            }
        case .failed:
            PageRow(title: service.name, subtitle: "Signing in didn't finish", trailing: .pill("Try again", action: { connect(service) }), warning: true) { OwnServiceLogo(service: service) }
        }
    }
}

/// A connected account: the row opens its page, the switch is "Use with <agent>" (ink, never purple).
struct OwnUseRow: View {
    let service: OwnService
    let email: String?
    let isOn: Bool
    var enabled = true
    let label: String
    var open: (() -> Void)?
    let set: (Bool) -> Void

    var body: some View {
        HStack(spacing: 8) {
            Button { open?() } label: {
                HStack(spacing: 14) {
                    OwnServiceLogo(service: service).frame(width: 46, height: 46)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(service.name).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                        // "ben.l@gmail.com · read only" on one line; when it doesn't fit the email shows alone, cut in the middle.
                        ViewThatFits(in: .horizontal) {
                            Text("\(email ?? "Connected") · read only").lineLimit(1).fixedSize(horizontal: true, vertical: false)
                            Text(email ?? "Connected").lineLimit(1).truncationMode(.middle)
                        }
                        .font(.subheadline).foregroundStyle(Palette.secondary)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(open == nil)
            Toggle(isOn: Binding(get: { isOn }, set: set)) { EmptyView() }
                .toggleStyle(.kithInk)
                .labelsHidden()
                .fixedSize()
                .disabled(!enabled)
                .accessibilityLabel(label)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: - Connect sheet

/// Three promises, "Use with", the fine print and "Continue to Google"; then the same sheet waits, and says done or failed.
public struct OwnAccountConnectSheet: View {
    let model: OwnAccountConnectModel
    let owner: String
    /// An agent's display name by its id.
    let name: (String) -> String
    /// The computer's own name ("Studio Mac").
    let computer: String
    let done: () -> Void
    @Environment(\.openURL) private var openURL
    @Environment(\.dismissModal) private var dismiss

    public init(model: OwnAccountConnectModel, owner: String, computer: String, name: @escaping (String) -> String, done: @escaping () -> Void) {
        self.model = model
        self.owner = owner
        self.computer = computer
        self.name = name
        self.done = done
    }

    private var service: OwnService { model.service }
    /// The agents switched on now: the copy follows the switches.
    private var switchedOn: [String] { model.chosen.map(name) }

    public var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Connect \(service.name)")
            switch model.phase {
            case .intro, .starting: intro
            case .waiting(let url), .tooLong(let url): waiting(url)
            case .done(let email, let failed): finished(email: email, failures: failed)
            case .failed: failed
            }
        }
        .background(Palette.background)
        .onDisappear { model.stop(); done() }
    }

    private var starting: Bool { model.phase == .starting }

    private var intro: some View {
        PageScroll {
            VStack(spacing: 12) {
                OwnServiceLogo(service: service, size: 64)
                Text(OwnAccountWords.connectTitle(agents: switchedOn, owner: owner, service: service.name))
                    .font(.title3.weight(.semibold)).foregroundStyle(Palette.text).multilineTextAlignment(.center)
            }
            .frame(maxWidth: .infinity)
            VStack(alignment: .leading, spacing: 16) {
                promise("lock", "Read only", OwnAccountWords.readOnlyLine(agents: switchedOn, owner: owner))
                promise("bubble.left", "In your chats only", OwnAccountWords.chatsOnly(owner: owner))
                promise("externaldrive", "Kept on \(OwnAccountWords.possessive(owner)) side", OwnAccountWords.keptLine(agents: switchedOn, owner: owner, computer: computer))
            }
            PageSection("Use with") {
                PageGrid {
                    ForEach(model.agents, id: \.self) { agent in
                        HStack(spacing: 14) {
                            Text(name(agent)).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                            Spacer(minLength: 0)
                            Toggle(isOn: Binding(get: { model.use[agent] ?? false }, set: { model.use[agent] = $0 })) { EmptyView() }
                                .toggleStyle(.kithInk).labelsHidden().fixedSize()
                                .accessibilityLabel("Use with \(name(agent))")
                        }
                        .padding(.horizontal, 12).padding(.vertical, 10)
                    }
                }
                PageFooter(OwnAccountWords.fineprint)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 8) {
                if let refusal = model.refusal { Text(refusal).font(.footnote).foregroundStyle(Palette.danger).multilineTextAlignment(.center) }
                Button { begin() } label: {
                    ZStack {
                        Text("Continue to Google").opacity(starting ? 0 : 1)
                        if starting { Spinner(size: 18) }
                    }
                    .font(.headline)
                    .frame(maxWidth: .infinity, minHeight: 50)
                }
                .buttonStyle(.ink)
                .disabled(starting)
            }
            .padding(.horizontal, 20).padding(.top, 10).padding(.bottom, 8)
            .background(Palette.background)
        }
    }

    private func promise(_ icon: String, _ title: String, _ line: String) -> some View {
        HStack(alignment: .top, spacing: 14) {
            TileIcon(systemName: icon).frame(width: 46, height: 46)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                Text(line).font(.subheadline).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func begin() { model.begin { openURL($0) } }

    private func waiting(_ url: URL) -> some View {
        let long: Bool = { if case .tooLong = model.phase { true } else { false } }()
        return CardForm {
            CardSection(footer: long ? nil : "This updates by itself when you're done.") {
                Text(long ? OwnAccountWords.stillWaiting : "Sign in to \(service.name) in your browser.")
                    .foregroundStyle(Palette.text)
                if long {
                    // A new page: the old address may be spent, and the host makes a fresh one on every start.
                    Button("Try again", systemImage: "arrow.clockwise") { begin() }.buttonStyle(.secondary)
                } else {
                    Button("Open the sign-in page again", systemImage: "safari") { openURL(url) }.buttonStyle(.secondary)
                    HStack(spacing: 8) {
                        Spinner()
                        Text("Waiting for Google…").foregroundStyle(Palette.secondary)
                    }
                }
            }
        }
    }

    private func finished(email: String?, failures: [OwnUseFailure]) -> some View {
        let used = model.chosen.filter { agent in !failures.contains { $0.agent == agent } }
        // Never a done mark while nobody can use it.
        let nobody = used.isEmpty && !failures.isEmpty
        let canRetry = failures.contains { $0.refusal == nil }
        return VStack(spacing: 0) {
            CardForm {
                CardSection {
                    if nobody {
                        Label {
                            Text(OwnAccountWords.connectedNoAgent).foregroundStyle(Palette.text)
                        } icon: { Image(systemName: "exclamationmark.circle").foregroundStyle(Palette.attention) }
                    } else {
                        Label {
                            Text(OwnAccountWords.connected(used.map(name))).foregroundStyle(Palette.text)
                        } icon: { DoneMark() }
                    }
                    Text("\(email ?? service.name) · read only").font(.subheadline).foregroundStyle(Palette.secondary)
                    ForEach(failures, id: \.agent) { failure in
                        Text("\(name(failure.agent)): \(failure.refusal ?? OwnAccountWords.notReached(computer: computer))")
                            .font(.subheadline).foregroundStyle(Palette.attention)
                    }
                }
            }
            VStack(spacing: 8) {
                if canRetry {
                    Button { Task { await model.retryUse() } } label: {
                        ZStack {
                            Text("Try again").opacity(model.retrying ? 0 : 1)
                            if model.retrying { Spinner(size: 18) }
                        }
                        .font(.headline).frame(maxWidth: .infinity, minHeight: 50)
                    }
                    .buttonStyle(.ink)
                    .disabled(model.retrying)
                    Button { dismiss() } label: { Text("Done").font(.headline).frame(maxWidth: .infinity, minHeight: 44) }
                        .buttonStyle(.secondary)
                } else {
                    Button { dismiss() } label: { Text("Done").font(.headline).frame(maxWidth: .infinity, minHeight: 50) }
                        .buttonStyle(.ink)
                }
            }
            .padding(.horizontal, 20).padding(.bottom, 8)
        }
    }

    private var failed: some View {
        VStack(spacing: 0) {
            CardForm {
                CardSection {
                    Label {
                        Text("Signing in to \(service.name) didn't finish.").foregroundStyle(Palette.text)
                    } icon: { Image(systemName: "xmark").foregroundStyle(Palette.danger) }
                    Text("Nothing was connected.").font(.subheadline).foregroundStyle(Palette.secondary)
                }
            }
            Button { begin() } label: { Text("Try again").font(.headline).frame(maxWidth: .infinity, minHeight: 50) }
                .buttonStyle(.ink)
                .padding(.horizontal, 20).padding(.bottom, 8)
        }
    }
}

// MARK: - Account page

/// One connected account: its state, Use with per shared agent, where it is kept, and Disconnect.
public struct OwnAccountPage: View {
    let model: OwnAccountsModel
    let service: OwnService
    let owner: String
    /// "Kai's Studio Mac".
    let computer: String
    let name: (String) -> String
    let back: () -> Void
    let reconnect: () -> Void
    /// Called after Disconnect went through; the caller goes back and shows the toast.
    let disconnected: () -> Void
    @Environment(\.openURL) private var openURL
    @State private var confirming = false
    @State private var working = false

    public init(model: OwnAccountsModel, service: OwnService, owner: String, computer: String, name: @escaping (String) -> String,
                back: @escaping () -> Void, reconnect: @escaping () -> Void, disconnected: @escaping () -> Void) {
        self.model = model
        self.service = service
        self.owner = owner
        self.computer = computer
        self.name = name
        self.back = back
        self.reconnect = reconnect
        self.disconnected = disconnected
    }

    private var account: HostContract.OwnAccount? { model.account(service.connector) }
    private var state: OwnAccountRowState { model.state(connector: service.connector) }

    public var body: some View {
        PageScroll {
            VStack(spacing: 8) {
                OwnServiceLogo(service: service, size: 64)
                Text(service.name).font(.title2.weight(.semibold)).foregroundStyle(Palette.text)
                statusLine
            }
            .frame(maxWidth: .infinity)
            switch state {
            case .signedOut: signedOutCard
            case .failed: failedCard
            case .notConnected: Button("Connect", action: reconnect).buttonStyle(.secondary).frame(maxWidth: .infinity)
            case .connected, .connecting, .turnedOff: EmptyView()
            }
            PageSection("Use with") {
                PageGrid {
                    ForEach(model.agents, id: \.agent) { entry in
                        if entry.allowed {
                            // A sign-in that isn't there yet, or never finished, is used by nobody.
                            let kept = account?.state == .connected || account?.state == .signedOut
                            let on = kept && account?.usedBy.contains(entry.agent) == true
                            HStack(spacing: 14) {
                                Text(name(entry.agent)).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                                Spacer(minLength: 0)
                                Toggle(isOn: Binding(get: { on }, set: { v in Task { await model.setUse(agent: entry.agent, connector: service.connector, on: v) } })) { EmptyView() }
                                    .toggleStyle(.kithInk).labelsHidden().fixedSize()
                                    .disabled(model.busy.contains("\(entry.agent)/\(service.connector)") || account?.state != .connected)
                                    .accessibilityLabel("Use with \(name(entry.agent))")
                            }
                            .padding(.horizontal, 12).padding(.vertical, 10)
                        } else {
                            HStack {
                                Text(name(entry.agent)).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                                Spacer(minLength: 8)
                                Text("\(owner) hasn't allowed it").font(.subheadline).foregroundStyle(Palette.secondary)
                            }
                            .padding(.horizontal, 12).padding(.vertical, 10)
                        }
                    }
                }
            }
            PageSection("Where it's kept") {
                PageGrid {
                    PageRow(title: "Read only", subtitle: "No changing or deleting") { TileIcon(systemName: "lock") }
                    PageRow(title: "Sign-in", subtitle: "In \(OwnAccountWords.possessive(owner)) Composio account") { TileIcon(systemName: "key") }
                    PageRow(title: "What agents read", subtitle: "Saved on \(computer)") { TileIcon(systemName: "desktopcomputer") }
                    PageRow(title: "Remove access at Google", subtitle: "In your Google Account", trailing: .external,
                            open: { if let url = URL(string: service.manageURL) { openURL(url) } }) { TileIcon(systemName: "globe") }
                }
                PageFooter(OwnAccountWords.accountFooter(owner: owner))
            }
            if let error = model.error { PageErrorLine(error) }
            // Whatever the switches say, an account that exists can be disconnected. A failed one holds no sign-in.
            if let account, account.state != .failed {
                Button { confirming = true } label: {
                    Text("Disconnect \(service.name)").font(.body.weight(.semibold)).foregroundStyle(Palette.danger)
                        .frame(maxWidth: .infinity, minHeight: 48).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(working)
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            ScreenHeader { BackButton(label: owner, action: back) } title: { EmptyView() } trailing: { EmptyView() }
        }
        .background(Palette.background)
        .kithDialog(OwnAccountWords.disconnectTitle(service: service.name), isPresented: $confirming,
                    message: OwnAccountWords.disconnectMessage(owner: owner)) {
            [DialogAction("Disconnect", destructive: true) {
                working = true
                Task {
                    if await model.disconnect(service.connector) { disconnected() }
                    working = false
                }
            }]
        }
    }

    /// Green only when connected.
    private var statusLine: some View {
        let (dot, words): (Color, String) = switch state {
        case .connected(let email, _): (Palette.added, email.map { "Connected · \($0)" } ?? "Connected")
        case .connecting: (Palette.tertiary, "Waiting for Google…")
        case .signedOut: (Palette.attention, "Signed out at Google")
        case .failed: (Palette.attention, "Signing in didn't finish")
        case .turnedOff: (Palette.tertiary, "\(owner) turned this off")
        case .notConnected: (Palette.tertiary, "Not connected")
        }
        return HStack(spacing: 6) {
            Circle().fill(dot).frame(width: 8, height: 8)
            Text(words).font(.subheadline).foregroundStyle(Palette.secondary)
        }
    }

    private var signedOutCard: some View {
        // Only the agents with Use on; none on reads as the owner's agents.
        let who = OwnAccountWords.list((account?.usedBy ?? []).map(name))
        let subject = who.isEmpty ? "\(OwnAccountWords.possessive(owner)) agents" : who
        return card("\(service.name) signed out", "\(subject) can't read your Drive until you sign in again.", button: "Sign in")
    }

    private var failedCard: some View {
        card("Signing in to \(service.name) didn't finish.", "Nothing was connected.", button: "Try again")
    }

    private func card(_ title: String, _ line: String, button: String) -> some View {
        CardSection {
            VStack(alignment: .leading, spacing: 6) {
                Text(title).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
                Text(line).font(.subheadline).foregroundStyle(Palette.secondary)
                Button(button, action: reconnect).buttonStyle(.secondary)
            }
            .padding(12)
        }
    }
}

// MARK: - You > Kai

/// "Your accounts on Kai's Mac": one row per connected account, once the guest has one.
public struct YourAccountsSection: View {
    let model: OwnAccountsModel
    let owner: String
    let name: (String) -> String
    let open: (OwnService) -> Void
    /// Opens the connect sheet: a signed-out row's "Sign in", and "Try again" on a failed sign-in, which has no page to open.
    let connect: (OwnService) -> Void

    public init(model: OwnAccountsModel, owner: String, name: @escaping (String) -> String, open: @escaping (OwnService) -> Void,
                connect: @escaping (OwnService) -> Void) {
        self.connect = connect
        self.model = model
        self.owner = owner
        self.name = name
        self.open = open
    }

    public var body: some View {
        if !model.unsupported, !model.accounts.isEmpty {
            PageSection("Your accounts on \(OwnAccountWords.possessive(owner)) Mac") {
                PageGrid {
                    ForEach(model.accounts, id: \.connector) { account in
                        row(OwnService.named(account.connector))
                    }
                }
                // A choice kept from a closed sheet can be refused: say the host's sentence.
                if let error = model.error { PageErrorLine(error) }
            }
        }
    }

    @ViewBuilder private func row(_ service: OwnService) -> some View {
        switch model.state(connector: service.connector) {
        case .connected:
            pageRow(service, model.usedLine(service.connector, name: name))
        case .connecting:
            pageRow(service, "Waiting for Google…")
        case .signedOut:
            signedOutRow(service)
        case .turnedOff:
            pageRow(service, "\(owner) turned this off")
        case .failed:
            PageRow(title: service.name, subtitle: "Signing in didn't finish", trailing: .pill("Try again", action: { connect(service) }), warning: true) {
                OwnServiceLogo(service: service)
            }
        // Only listed accounts have a row.
        case .notConnected:
            EmptyView()
        }
    }

    private func pageRow(_ service: OwnService, _ subtitle: String) -> some View {
        PageRow(title: service.name, subtitle: subtitle, trailing: .chevron, open: { open(service) }) { OwnServiceLogo(service: service) }
    }

    /// Two taps: the row opens the page, "Sign in" the connect sheet. A `PageRow` pill is only a look once the row opens something.
    private func signedOutRow(_ service: OwnService) -> some View {
        HStack(spacing: 8) {
            Button { open(service) } label: {
                HStack(spacing: 14) {
                    OwnServiceLogo(service: service).frame(width: 46, height: 46)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(service.name).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                        Text("Signed out at Google").font(.subheadline).foregroundStyle(Palette.warning)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Button { connect(service) } label: {
                Text("Sign in")
                    .font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
                    .padding(.horizontal, 16).padding(.vertical, 7)
                    .background(Palette.bubbleAgent, in: Capsule())
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Which chat is the owner's, for "Ask Kai": the live contact called the owner, else the only live contact.
public enum OwnerChat {
    public static func contact(owner: String, computerId: String? = nil, in contacts: [Contact]) -> Contact? {
        let live = contacts.filter(\.live)
        // The contact whose computers include the one the agent runs on is the owner, whatever the name says.
        if let computerId, let hit = live.first(where: { $0.directory?.computers.contains { $0.computerId == computerId } == true }) { return hit }
        if let named = live.first(where: { PersonChatNames.display($0).localizedCaseInsensitiveCompare(owner) == .orderedSame }) { return named }
        return live.count == 1 ? live.first : nil
    }
}
