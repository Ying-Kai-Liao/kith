import KithKit
import SwiftUI

/// The pages an agent's page opens (mock keys a:, agadv:, agkeys:, perms:, aga:, and the memory and routines lists).
enum AgentSubpage: Hashable {
    case advanced, keys, permissions, people, memory, routines, topics, accounts, backups
    /// One connection (a connector's id), opened from the Connections rows.
    case connection(String)

    /// Pages drawn on the v5 inner-page shell, which brings its own bar and scroll.
    var usesInnerPage: Bool {
        switch self {
        case .advanced, .permissions, .accounts, .backups, .routines, .memory, .connection: true
        default: false
        }
    }

    /// What its Back button says: the page it was opened from.
    func back(agent: String) -> String {
        switch self {
        case .permissions, .accounts, .keys: "Advanced"
        case .backups: "Accounts"
        default: agent
        }
    }

    /// The stack that holds this page when it is the first thing shown (demo shots, a routine's link): its parents under it.
    var trail: [AgentSubpage] {
        switch self {
        case .permissions, .accounts, .keys: [.advanced, self]
        case .backups: [.advanced, .accounts, self]
        default: [self]
        }
    }

    var symbol: String {
        switch self {
        case .advanced: "slider.horizontal.3"
        case .keys: "key"
        case .permissions: "hand.raised"
        case .people: "person.2"
        case .memory: "brain"
        case .routines: "clock"
        case .topics: "text.bubble"
        case .accounts: "person.crop.circle"
        case .backups: "externaldrive"
        case .connection: "link"
        }
    }

    var title: String {
        switch self {
        case .advanced: "Advanced"
        case .keys: "Keys"
        case .permissions: "Asks before"
        case .people: "People"
        case .memory: "Memory"
        case .routines: "Routines"
        case .topics: "Topics"
        case .accounts: "Accounts"
        case .backups: "Backups"
        case .connection: "Connection"
        }
    }
}

/// A kith agent's page, owner only: the face, then one scroll of rows, and Advanced for the rest. Replaces the old
/// four-tab sheet (Details, Memory, Access, Settings) for an agent; a guest and any other bot keep that sheet. The root
/// is an `InnerPage(root: true)` of the sheet; every sub-page pushes on the sheet's own stack, so swipe-back works.
struct AgentPageView: View {
    let botId: String
    let call: CallAction?
    private let routineId: String?
    @Environment(BotStore.self) private var model
    @Environment(AccountStore.self) private var accounts: AccountStore?
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.agentShareSheet) private var shareSheet
    @State private var path: [AgentSubpage]
    @State private var draft: BotDraft?
    @State private var saveError: String?
    @State private var saving: Task<Void, Never>?
    @State private var kith: KithInfoStore?
    @State private var access: AccessStore?
    @State private var tools: AgentToolsStore
    @State private var usage: AgentUsage?
    @State private var usageFailed = false
    @State private var topics: AgentTopics?
    @State private var topicsFailed = false
    @State private var pickingLook = false
    @State private var editingInstructions = false
    @State private var showingUsage = false
    @State private var editingLimit = false
    @State private var sharing = false
    @State private var browsingExtensions = false
    @State private var addingConnector = false
    @State private var removingConnector: KithAgentConnector?
    @State private var connectingApp: ComposioApp?
    @State private var keyingConnector: InstalledConnector?
    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(\.openURL) private var openURL

    init(botId: String, request: DetailsRequest, call: CallAction?) {
        self.botId = botId
        self.call = call
        _tools = State(initialValue: AgentToolsStore(botId: botId))
        routineId = request.routineId
        let first: AgentSubpage? = request.routineId != nil ? .routines : request.subpage ?? Self.subpage(for: request.tab)
        _path = State(initialValue: first?.trail ?? [])
    }

    /// The old sheet's tab, as the page that holds its things now.
    static func subpage(for tab: DetailsTab) -> AgentSubpage? {
        switch tab {
        case .details: nil
        case .memory: .memory
        case .access: .permissions
        case .settings: .advanced
        }
    }

    private var bot: Bot? { model.bots[botId] }
    private var agent: String { bot?.hqAgent ?? "" }
    private var name: String { bot?.name ?? "this agent" }
    private var shown: BotSections { BotSections(info: kith?.info, unsupportedHost: kith?.unavailable ?? true) }
    private var offline: Bool { model.isOffline }

    var body: some View {
        NavigationStack(path: $path) {
            root
                .navigationDestination(for: AgentSubpage.self) { page($0) }
        }
        .background(Palette.background)
        .task(id: botId) { draft = bot.map(BotDraft.init) }
        .task(id: "\(botId)/\(agent)") {
            guard !agent.isEmpty else { kith = nil; return }
            let store = kith?.botId == botId ? kith! : KithInfoStore(botId: botId) { try await model.ready() }
            kith = store
            await store.load()
        }
        .task(id: "access/\(botId)/\(agent)") {
            guard !agent.isEmpty else { access = nil; return }
            let store = access?.agent == agent ? access! : AccessStore(agent: agent) { try await model.ready() }
            access = store
            await store.load()
        }
        .task(id: "usage/\(agent)") { await loadUsage() }
        .task(id: "topics/\(agent)") { await loadTopics() }
        .onChange(of: draft) { _, draft in autosave(draft) }
        .kithSheet(isPresented: $pickingLook) {
            if let binding = Binding($draft) { ColourSheet(draft: binding, editsName: true) }
        }
        .kithSheet(isPresented: $editingInstructions) {
            if let binding = Binding($draft) { InstructionsEditor(text: binding.description) }
        }
        .kithSheet(isPresented: $showingUsage) {
            AgentSpendSheet(store: model, agent: agent) { Task { await loadUsage() } }
        }
        .kithSheet(isPresented: $editingLimit) {
            if let usage {
                LimitSheet(store: model, view: usage, cancel: { editingLimit = false }) { saved in
                    self.usage = saved
                    editingLimit = false
                }
            }
        }
        .kithSheet(isPresented: $browsingExtensions) { MarketplaceView() }
        .kithSheet(isPresented: $addingConnector) {
            AddConnectorSheet(agentName: name, tools: tools) { browsingExtensions = true }
        }
        .kithDialog(
            "Remove \(removingConnector?.name ?? "")?",
            isPresented: Binding(get: { removingConnector != nil }, set: { if !$0 { removingConnector = nil } }),
            message: removingConnector.map {
                "\(name) stops using it. It stays installed for your other agents."
                    + ($0.declared ? " Its package asks for this connector, so it may ask again." : "")
            }
        ) {
            guard let c = removingConnector else { return [] }
            return [DialogAction("Remove", destructive: true) {
                Task {
                    await tools.disconnect(c.name, model)
                    if case .connection(c.name) = path.last { pop() }
                }
            }]
        }
        .kithSheet(item: $connectingApp) { app in
            // The sign-in only; this agent gets it below, so the sheet doesn't ask who else may use it.
            ComposioConnectSheet(app: app, picker: false) {
                Task {
                    await tools.connect(ComposioApp.connectorId(app.slug), model)
                }
            }
        }
        .kithSheet(item: $keyingConnector) { c in ConnectorCredentialEditor(connector: c) }
        .onChange(of: keyingConnector) { _, now in if now == nil { Task { await tools.refresh(model) } } }
        // A card approval or an install elsewhere changes what the agent holds; read it again.
        .task(id: model.installedConnectors.map(\.id)) { await tools.refresh(model) }
        .onChange(of: browsingExtensions) { _, open in if !open { Task { await tools.refresh(model) } } }
        .kithSheet(isPresented: $sharing) { shareSheet?.make(model, agent, name) }
    }

    // MARK: the page

    @ViewBuilder private var root: some View {
        if let bot {
            // The face is the page's one picture; Message, Call and Share are its actions.
            InnerPage(bot.name, root: true, thing: true) {
                face(bot)
            } context: {
                if let line = oneLine(bot) { PageContextLine(line) }
            } content: {
                if offline {
                    PageEmptyLine("\(model.hostName) is offline. Rows that need it are off until it's back.")
                }
                if let failure = kith?.failure {
                    PageErrorLine("Kith couldn't answer: \(failure)", retry: { Task { await kith?.load(refresh: true) } })
                }
                AgentGlance(usage: usage, usageFailed: usageFailed, usageEnabled: !offline && usage != nil,
                            people: peopleList, peopleEnabled: access?.available != false,
                            topics: topics, topicsFailed: topicsFailed, topicsEnabled: !offline && topics != nil,
                            openUsage: { showingUsage = true }, openPeople: { path.append(.people) }, openTopics: { path.append(.topics) })
                FollowUpsSection(followUps: KithFollowUps.group(jobs: kith?.info?.schedules ?? [], ended: kith?.info?.followUpsEnded ?? [], botId: botId), store: model, botId: botId) { kith?.adopt($0) }
                if !bot.builtin { AgentRoutinesSection(kith: kith) { path.append(.routines) } }
                AgentConnectionsSection(agentName: name, tools: tools, offline: offline, seeAll: { browsingExtensions = true },
                                        add: { addingConnector = true }, retry: { Task { await tools.refresh(model) } },
                                        actions: connectionActions)
                    .id("connections")
                AgentSkillsSection(info: kith?.info, seeAll: { browsingExtensions = true })
                    .id("skills")
                settingsRows(bot)
            }
            .alert { if let connectionAlert { connectionAlert } }
            .actions { actions }
            .scrollDismissesKeyboard(.interactively)
            .modifier(KithRefresh(store: kith))
            .modifier(DemoAgentScroll(settled: kith?.info != nil))
        } else {
            InnerPage("Agent", root: true, thing: true) {
                Circle().fill(Palette.panel).frame(width: 64, height: 64)
            } context: {
                EmptyView()
            } content: {
                PageSkeleton(rows: 3)
            }
        }
    }

    /// The face with the pencil that edits its name and look.
    private func face(_ bot: Bot) -> some View {
        CharacterAvatar(bot: bot, size: 64)
            .overlay(alignment: .bottomTrailing) {
                Button { pickingLook = true } label: {
                    Image(systemName: "pencil")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Palette.ink)
                        .frame(width: 22, height: 22)
                        .background(Palette.panel, in: Circle())
                        .overlay(Circle().strokeBorder(Palette.background, lineWidth: 2))
                }
                .buttonStyle(.plain)
                .offset(x: 4, y: 2)
                .disabled(draft == nil)
                .accessibilityLabel("Edit name and look")
            }
    }

    /// What the agent is, in a line: kith's description, else the one on the bot.
    private func oneLine(_ bot: Bot) -> String? {
        let text = kith?.info?.description ?? bot.description
        return text.isEmpty ? nil : text.oneLine(limit: 44)
    }

    private var actions: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                pill("Message", "bubble.left.fill") { dismiss() }
                if let call {
                    pill("Call", "phone.fill", enabled: call.blocked == nil, action: call.start)
                }
                if model.isOwner, shareSheet != nil, AgentShare.canShare(hqAgent: agent) {
                    pill("Share", "person.badge.plus", enabled: !offline) { sharing = true }
                }
            }
            if let reason = call?.blocked {
                Text(reason).font(.caption).foregroundStyle(Palette.secondary)
            }
        }
    }

    private func pill(_ title: String, _ icon: String, enabled: Bool = true, action: @escaping () -> Void) -> some View {
        PagePill(title: title, systemImage: icon, action: action)
            .disabled(!enabled)
            .opacity(enabled ? 1 : 0.4)
    }

    // MARK: settings rows

    /// Advanced and Hide as rows, then Delete as the page's end button. There is no pause for an agent today, so there
    /// is no Pause row.
    @ViewBuilder private func settingsRows(_ bot: Bot) -> some View {
        PageGrid {
            PageRow(title: "Memory", subtitle: memoryLine, trailing: .chevron, open: { path.append(.memory) }) {
                TileIcon(systemName: "brain")
            }
            PageRow(title: "Advanced", subtitle: "Asks before, model and more", trailing: .chevron, open: { path.append(.advanced) }) {
                TileIcon(systemName: "slider.horizontal.3")
            }
            PageRow(title: bot.hidden ? "Show in Chat" : "Hide from Chat",
                    subtitle: bot.hidden ? "Hidden from the Chat list" : "Its chat and files stay",
                    dimmed: offline, open: offline ? nil : { model.setHidden(bot, !bot.hidden) }) {
                TileIcon(systemName: bot.hidden ? "eye" : "eye.slash")
            }
        }
        if let saveError { PageErrorLine(saveError) }
        PageEndButton("Delete \(bot.name)", role: .destructive,
                      confirm: (title: "Delete \(bot.name)?", message: "Its chats, memory and files go, and its routines stop. Files it changed on your computer stay.", // pronoun-ok: about bots, agents or things
                                action: "Delete \(bot.name)"), asking: DemoScreens.name == "agent-delete-confirm") {
            model.delete(bot)
            dismiss()
        }
        .disabled(offline)
        .id("agent-end")
    }

    /// "<N> notes · changed <when>", with only the parts kith has.
    private var memoryLine: String {
        guard let memory = kith?.info?.memory else { return "" }
        var parts: [String] = []
        if !memory.files.isEmpty { parts.append(memory.files.count == 1 ? "1 note" : "\(memory.files.count) notes") }
        if let latest = memory.files.compactMap({ $0.modified?.date }).max() {
            parts.append("changed " + latest.formatted(.relative(presentation: .named)))
        }
        return parts.joined(separator: " · ")
    }

    private var limitValue: String {
        guard let usage else { return usageFailed ? "Unavailable" : "…" }
        return usage.limit.map { Spend.money($0) + " a month" } ?? "None"
    }

    /// Who may use it, for the People card; nil while that loads.
    private var peopleList: [AccessTab.Person]? { access?.persons }

    // MARK: subpages

    @ViewBuilder private func page(_ subpage: AgentSubpage) -> some View {
        if subpage == .memory {
            HqMemoryPage(botId: botId, kith: kith, back: name)
        } else if subpage.usesInnerPage {
            // These pages are InnerPages: they draw their own bar, header and scroll, and Back pops one level.
            content(subpage)
                .modifier(KithRefresh(store: kith))
        } else {
            plainPage(subpage)
        }
    }

    /// Keys, People and Topics keep their content and take the shell around it.
    private func plainPage(_ subpage: AgentSubpage) -> some View {
        InnerPage(subpage.title, back: subpage.back(agent: name)) {
            TileIcon(systemName: subpage.symbol).frame(width: 36, height: 36)
        } context: {
            PageContextLine(name)
        } content: {
            content(subpage)
                .environment(\.cardStyle, .outlined)
                .environment(\.noteLines, 3)
        }
        .modifier(KithRefresh(store: kith))
    }

    private func pop() { if !path.isEmpty { path.removeLast() } }

    /// What an inner-page subpage shows while the draft or the access store it needs is not there yet.
    private func loadingPage(_ subpage: AgentSubpage) -> some View {
        InnerPage(subpage.title, back: subpage.back(agent: name)) {
            TileIcon(systemName: subpage.symbol).frame(width: 36, height: 36)
        } context: {
            PageContextLine(name)
        } content: {
            PageSkeleton(rows: 3)
        }
    }

    @ViewBuilder private func content(_ subpage: AgentSubpage) -> some View {
        switch subpage {
        case .advanced:
            if let draft = Binding($draft) {
                AgentAdvancedPage(name: name, draft: draft, kith: kith, access: access, shown: shown,
                                  open: { path.append($0) }, goBack: pop, askBuilder: builderAsk, askAgent: { ask(botId, $0) },
                                  rules: AgentAdvancedRules(
                                      asksBefore: AgentPermissions.askLabel(kith?.info) ?? "…", limit: limitValue,
                                      limitEnabled: !offline && usage != nil, rolePrompt: shown.instructions ? nil : kith?.info?.role?.prompt,
                                      editInstructions: { editingInstructions = true }, editLimit: { editingLimit = true })
                )
            } else {
                loadingPage(subpage)
            }
        case .keys:
            if let access { AgentKeysPage(store: access) }
        case .permissions:
            if let access {
                AgentPermissionsPage(name: name, store: access, kith: kith, ask: { ask(botId, $0) }, goBack: pop)
            } else {
                loadingPage(subpage)
            }
        case .accounts:
            HarnessAccountsSection(store: model, back: "Advanced", goBack: pop, openBackups: { path.append(.backups) })
        case .backups:
            BackupsComputerSection(store: model, back: "Accounts", goBack: pop)
        case .people:
            if let access {
                VStack(alignment: .leading, spacing: 24) {
                    AccessTabView(store: access, kith: kith).people
                    AgentWebsitesSection(store: access)
                }
            }
        case .memory:
            EmptyView()
        case .topics:
            AgentTopicsPage(name: name, topics: topics)
        case .connection(let id):
            AgentConnectionPage(name: id, agentName: name, tools: tools, offline: offline, actions: connectionActions,
                                remove: { removingConnector = $0 })
        case .routines:
            // A routine's page pushes on the sheet's stack too.
            AgentRoutinesPage(botId: botId, name: name, initialId: routineId, kith: kith, leave: { dismiss() })
        }
    }

    // MARK: connections

    /// Open pushes the connection's page. Fix is the row's pill: a Composio app signs in through its sheet, a connector that
    /// needs a key opens the key editor, anything else runs the native sign-in and then gives it to this agent.
    private var connectionActions: ConnectionActions {
        ConnectionActions(open: { path.append(.connection($0.name)) }, fix: { fix($0) })
    }

    private func fix(_ c: KithAgentConnector) {
        let installed = model.installedConnectors.first { $0.id == c.name }
        if let slug = c.composioSlug {
            connectingApp = installed.flatMap(ComposioApp.init(installed:)) ?? ComposioApp(slug: slug, name: tools.title(of: c))
        } else if c.connectionState == .needsKey, let installed {
            keyingConnector = installed
        } else {
            let flow = ConnectorSignInFlow(model: model, webAuthenticationSession: webAuthenticationSession, openURL: openURL)
            // A remote connector signed out on this computer needs the sign-in; one that is only not given yet does not.
            let signIn = c.connectionState == .signedOut || installed?.needsSignIn == true
            Task { await tools.connectFromRow(c.name, signIn: signIn, flow: flow, model) }
        }
    }

    /// The top banner: the first signed-out connection, with its fix.
    private var connectionAlert: PageAlert? {
        guard let c = ConnectionLine.firstProblem(tools.connectors) else { return nil }
        let title = tools.title(of: c)
        return PageAlert(title: "\(title) is signed out", detail: "\(name) can't use it until it's signed in again.",
                         action: .init("Reconnect") { fix(c) })
    }

    // MARK: asking in chat

    /// builder's chat, when this computer has one.
    private var builder: Bot? { model.agentBot("builder") }

    private var builderAsk: ((String) -> Void)? {
        guard builder != nil else { return nil }
        return { askBuilder($0) }
    }

    private func askBuilder(_ text: String) {
        guard let builder else { return }
        ask(builder.id, text)
    }

    /// Puts `text` in the box of `chat` and opens it. Nothing is sent: the person reads it and sends.
    private func ask(_ chat: String, _ text: String) {
        let current = model.composerDraft(for: chat)
        model.setComposerDraft(current.isEmpty ? text : current + "\n" + text, for: chat)
        if chat != botId, let accounts {
            accounts.selection = BotReference(accountId: accounts.selection?.accountId, computerId: model.computer.id, botId: chat)
        }
        dismiss()
    }

    // MARK: loading and saving

    private func loadUsage() async {
        guard !agent.isEmpty else { return }
        #if DEBUG
        if let demo = DemoAgent.usage { usage = demo; return }
        #endif
        do {
            usage = try await model.ready().agentUsage(agent, period: .month)
            usageFailed = false
        } catch {
            if usage == nil { usageFailed = true }
        }
    }

    /// Owner only (this page is); an older host without Work leaves the card unavailable.
    private func loadTopics() async {
        guard !agent.isEmpty else { return }
        #if DEBUG
        if let demo = DemoAgent.topics { topics = demo; return }
        #endif
        do {
            let host = try await model.ready()
            // Built here, not in the call: the ownership check reads the main-actor bot list.
            let answer = try await host.workItems(project: nil, agent: agent)
            topics = AgentTopics(answer) { chat in chat == botId || model.bots[chat]?.hqAgent == agent }
            topicsFailed = false
        } catch {
            if topics == nil { topicsFailed = true }
        }
    }

    /// Saves a moment after the last change; a refusal keeps the old value and says why.
    private func autosave(_ draft: BotDraft?) {
        saving?.cancel()
        guard let draft, let bot, draft != BotDraft(bot), draft.isValid else { return }
        saving = Task {
            try? await Task.sleep(for: .milliseconds(600))
            guard !Task.isCancelled else { return }
            do {
                _ = try await model.save(draft.normalized)
                saveError = nil
            } catch {
                saveError = "Not saved: \(error.localizedDescription)"
                if let bot = model.bots[botId] { self.draft = BotDraft(bot) }
            }
        }
    }
}

/// Pull to refresh asks kith again (`refresh: true`); other bots keep a page that doesn't pull.
struct KithRefresh: ViewModifier {
    let store: KithInfoStore?

    @ViewBuilder func body(content: Content) -> some View {
        if let store {
            content.refreshable { await store.load(refresh: true) }
        } else {
            content
        }
    }
}
