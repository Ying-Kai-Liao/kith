import KithKit
import SwiftUI

/// The pages an agent's page opens (mock keys a:, agadv:, agkeys:, perms:, aga:, and the memory and routines lists).
enum AgentSubpage: Hashable {
    case advanced, keys, permissions, people, memory, routines, topics, accounts, backups

    /// Pages drawn on the v5 inner-page shell, which brings its own bar and scroll.
    var usesInnerPage: Bool {
        switch self {
        case .advanced, .permissions, .accounts, .backups, .routines: true
        default: false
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
        }
    }
}

/// A kith agent's page, owner only: the face, then one scroll of rows, and Advanced for the rest. Replaces the old
/// four-tab sheet (Details, Memory, Access, Settings) for an agent; a guest and any other bot keep that sheet.
struct AgentPageView: View {
    let botId: String
    let call: CallAction?
    private let routineId: String?
    @Environment(BotStore.self) private var model
    @Environment(AccountStore.self) private var accounts: AccountStore?
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.agentShareSheet) private var shareSheet
    @State private var subpage: AgentSubpage?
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
    @State private var deleting: Bot?
    @State private var browsingExtensions = false
    @State private var addingConnector = false
    @State private var removingConnector: KithAgentConnector?

    init(botId: String, request: DetailsRequest, call: CallAction?) {
        self.botId = botId
        self.call = call
        _tools = State(initialValue: AgentToolsStore(botId: botId))
        routineId = request.routineId
        _subpage = State(initialValue: request.routineId != nil ? .routines : request.subpage ?? Self.subpage(for: request.tab))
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
        Group {
            if subpage == .memory {
                HqMemoryPage(botId: botId, kith: kith, back: name) { withAnimation(Motion.layout) { subpage = nil } }
            } else if let subpage { page(subpage) } else { root }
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
            return [DialogAction("Remove", destructive: true) { Task { await tools.disconnect(c.name, model) } }]
        }
        // A card approval or an install elsewhere changes what the agent holds; read it again.
        .task(id: model.installedConnectors.map(\.id)) { await tools.refresh(model) }
        .onChange(of: browsingExtensions) { _, open in if !open { Task { await tools.refresh(model) } } }
        .kithSheet(isPresented: $sharing) { shareSheet?.make(model, agent, name) }
        .deleteBotConfirmation($deleting) { dismiss() }
    }

    // MARK: the page

    private var root: some View {
        PageScroll {
            if let bot {
                header(bot)
                if offline {
                    PageEmptyLine("\(model.hostName) is offline. Rows that need it are off until it's back.")
                }
                AgentGlance(usage: usage, usageFailed: usageFailed, usageEnabled: !offline && usage != nil,
                            people: peopleList, peopleEnabled: access?.available != false,
                            topics: topics, topicsFailed: topicsFailed, topicsEnabled: !offline && topics != nil,
                            openUsage: { showingUsage = true }, openPeople: { subpage = .people }, openTopics: { subpage = .topics })
                FollowUpsSection(followUps: KithFollowUps.group(jobs: kith?.info?.schedules ?? [], ended: kith?.info?.followUpsEnded ?? [], botId: botId), store: model, botId: botId) { kith?.adopt($0) }
                AgentRoutinesSection(kith: kith) { subpage = .routines }
                AgentExtensionsSection(info: kith?.info, tools: tools, offline: offline, seeAll: { browsingExtensions = true },
                                       add: { addingConnector = true }, remove: { removingConnector = $0 })
                    .id("connectors-and-skills")
                settingsRows(bot)
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .modifier(KithRefresh(store: kith))
        .overlay(alignment: .topTrailing) { closeButton }
    }

    private var closeButton: some View {
        HStack(spacing: 8) {
            Spacer(minLength: 0)
            Button { dismiss() } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Palette.muted)
                    .frame(width: 28, height: 28)
                    .background(Palette.panel, in: Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Close details")
        }
        .padding(.top, 14)
        .padding(.horizontal, 16)
    }

    /// The face with the pencil, the name, one line about it, then Message, Call and Share.
    private func header(_ bot: Bot) -> some View {
        IdentityHeader(name: bot.name) {
            CharacterAvatar(bot: bot, size: 56)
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
        } context: {
            if let line = oneLine(bot) { PageContextLine(line) }
        } actions: {
            actions
        }
        // Clear of the close button.
        .padding(.trailing, 36)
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

    /// Advanced, then Hide and Delete: the settings look (`CardSection`) at the end of the page. There is no
    /// pause for an agent today, so there is no Pause row.
    @ViewBuilder private func settingsRows(_ bot: Bot) -> some View {
        VStack(spacing: 22) {
            CardSection {
                navRow("Advanced", icon: "slider.horizontal.3", value: "Asks before, model and more") { subpage = .advanced }
            }
            CardSection(footer: bot.hidden ? "Hidden from the Chat list. Show in Chat puts it back; its chat and files stay." : nil) {
                Button { model.setHidden(bot, !bot.hidden) } label: {
                    SheetRow(icon: bot.hidden ? "eye" : "eye.slash", title: bot.hidden ? "Show in Chat" : "Hide from Chat")
                }
                .buttonStyle(.plain)
                .disabled(offline)
                Button { deleting = bot } label: {
                    SheetRow(icon: "trash", title: "Delete \(bot.name)")
                }
                .buttonStyle(.plain)
                .disabled(offline)
            }
        }
        .environment(\.cardStyle, .outlined)
        .environment(\.noteLines, 2)
        if let saveError { PageErrorLine(saveError) }
    }

    private func navRow(_ title: String, icon: String, value: String, enabled: Bool = true, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            SheetRow(icon: icon, title: title, value: value, chevron: true)
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        // Still loading is not off: only a computer that is away dims the row.
        .opacity(enabled || !offline ? 1 : 0.5)
    }

    private var limitValue: String {
        guard let usage else { return usageFailed ? "Unavailable" : "…" }
        return usage.limit.map { Spend.money($0) + " a month" } ?? "None"
    }

    /// Who may use it, for the People card; nil while the ledger loads.
    private var peopleList: [AccessTab.Person]? {
        guard case .loaded(let grants) = access?.ledger else { return nil }
        return AccessTab.people(grants)
    }

    // MARK: subpages

    @ViewBuilder private func page(_ subpage: AgentSubpage) -> some View {
        if subpage.usesInnerPage {
            // These pages are InnerPages: they draw their own bar, header and scroll, and Back goes up one level.
            content(subpage)
                .modifier(KithRefresh(store: kith))
        } else {
            legacyPage(subpage)
        }
    }

    private func legacyPage(_ subpage: AgentSubpage) -> some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton { withAnimation(Motion.layout) { self.subpage = nil } }
            } title: {
                Text(subpage.title).font(.body.weight(.semibold)).foregroundStyle(Palette.ink)
            } trailing: {
                IconButton("Close", systemImage: "xmark") { dismiss() }
            }
            ScrollView {
                content(subpage)
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .padding(.bottom, 28)
                    .environment(\.cardStyle, .outlined)
                    .environment(\.noteLines, 3)
            }
            .scrollDismissesKeyboard(.interactively)
            .modifier(KithRefresh(store: kith))
        }
    }

    /// What an inner-page subpage shows while the draft or the access store it needs is not there yet.
    private func loadingPage(_ subpage: AgentSubpage) -> some View {
        InnerPage(subpage.title, back: subpage == .advanced ? name : "Advanced") {
            TileIcon(systemName: "slider.horizontal.3").frame(width: 36, height: 36)
        } context: {
            PageContextLine(name)
        } content: {
            PageSkeleton(rows: 3)
        }
        .onBack { self.subpage = subpage == .advanced ? nil : .advanced }
    }

    @ViewBuilder private func content(_ subpage: AgentSubpage) -> some View {
        switch subpage {
        case .advanced:
            if let draft = Binding($draft) {
                AgentAdvancedPage(name: name, draft: draft, kith: kith, access: access, shown: shown,
                                  open: { self.subpage = $0 }, goBack: { self.subpage = nil }, askBuilder: builderAsk, askAgent: { ask(botId, $0) },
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
                AgentPermissionsPage(name: name, store: access, kith: kith, ask: { ask(botId, $0) }, goBack: { self.subpage = .advanced })
            } else {
                loadingPage(subpage)
            }
        case .accounts:
            HarnessAccountsSection(store: model, back: "Advanced", goBack: { self.subpage = .advanced }, openBackups: { self.subpage = .backups })
        case .backups:
            BackupsComputerSection(store: model, back: "Accounts", goBack: { self.subpage = .accounts })
        case .people:
            if let access { AccessTabView(store: access, kith: kith).people }
        case .memory:
            EmptyView()
        case .topics:
            AgentTopicsPage(name: name, topics: topics)
        case .routines:
            // Its own stack: a routine's page pushes here, inside the sheet, and Back from the list returns to the agent's page.
            NavigationStack {
                AgentRoutinesPage(botId: botId, name: name, initialId: routineId, kith: kith, leave: { dismiss() },
                                  goBack: { withAnimation(Motion.layout) { self.subpage = nil } })
            }
        }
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
