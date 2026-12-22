import KithKit
import SwiftUI

/// Where Extensions can go from its page.
enum ExtensionsRoute: Hashable {
    case installedConnectors, installedSkills, agents, connectors, skills, make, apps, chatApps
}

/// The Marketplace (Grok Bot's layout): one page of agents, connectors and
/// skills for the bots on one computer (the store in the environment). Installing happens on that
/// computer; each bot turns connectors and skills on in its settings.
///
/// An `InnerPage`. As a sheet's first page (`back` nil) it holds its own stack and shows Close; pushed from You
/// (`back: "You"`) it lives in the stack it is given and shows Back.
public struct MarketplaceView: View {
    @Environment(BotStore.self) private var model
    @State private var search = ""
    /// Bumped on each submitted search, so every section searches again.
    @State private var searchToken = 0
    @State private var connectors = MarketplacePage<MarketConnector>()
    @State private var connectorRequest = UUID()
    @State private var connectorQuery = ""
    /// The registry page after the ones shown; nil at the end.
    @State private var connectorCursor: String?
    @State private var loadingMore = false
    @State private var skills: [MarketSkill] = []
    @State private var loadingConnectors = true
    @State private var loadingSkills = true
    @State private var error: String?
    @State private var installing: MarketConnector?
    @State private var busySkill: String?
    @State private var addingConnector = false
    @State private var writingSkill = false
    @State private var viewingSkill: SkillRef?
    @State private var agent: Backend?
    @State private var addingNode = false
    /// Agents shown before "Load more engines".
    @State private var agentLimit = 10
    @State private var route: ExtensionsRoute?
    /// The Composio apps behind the Apps page and the "Apps" section of a search, and the sheets their rows open.
    @State private var composio = ComposioCatalog()
    /// `kithConnectorsAvailable`: how many agents hold the connectors, for the Installed row.
    @State private var available: [KithAvailableConnector]?

    private let computers: [(id: ComputerID, label: String)]
    private let computer: Binding<ComputerID>?
    private let back: String?

    /// Each computer has its own marketplace; with `computer` set and more than one computer,
    /// the header switches between them (the caller swaps the `BotStore`).
    /// `back` names the page it was pushed from; nil makes it a sheet's root, with its own stack and a Close button.
    public init(computers: [(id: ComputerID, label: String)] = [], computer: Binding<ComputerID>? = nil, back: String? = nil) {
        self.computers = computers
        self.computer = computer
        self.back = back
    }

    private var query: String { search.trimmingCharacters(in: .whitespaces) }

    private var agents: [Backend] {
        let all = (model.hello?.backends ?? []).filter { $0.available || $0.installed == true || $0.curated == true }
        return query.isEmpty ? all : all.filter { $0.name.localizedCaseInsensitiveContains(query) }
    }

    private var shownSkills: [MarketSkill] {
        query.isEmpty ? skills : skills.filter { $0.name.localizedCaseInsensitiveContains(query) || $0.description.localizedCaseInsensitiveContains(query) }
    }

    public var body: some View {
        Group {
            if back == nil { NavigationStack { page } } else { page }
        }
        .background(Palette.background)
        .task {
            await model.refreshPlugins()
        }
        .task { await loadAvailable() }
        // Picks up CLIs installed or signed in outside Kith.
        .task { await model.refreshBackends() }
        .task { await loadConnectors() }
        .task { await composio.load(search: "", model) }
        .task {
            #if DEBUG
            if ConnectorsDemo.on {
                skills = ConnectorsDemo.catalogueSkills
                loadingSkills = false
                return
            }
            #endif
            do { skills = try await model.marketSkills() } catch { self.error = error.localizedDescription }
            loadingSkills = false
        }
        .kithSheet(item: $installing) { item in
            InstallConnectorSheet(item: item) { Task { await loadConnectors() } }
        }
        .kithSheet(isPresented: $addingConnector) { CustomConnectorSheet() }
        .kithSheet(item: $viewingSkill) { SkillSheet(skill: $0) }
        .kithSheet(isPresented: $writingSkill) { NewSkillSheet() }
        .kithSheet(item: $agent) { b in AgentSheet(initial: b) }
        .composioSheets(composio) { Task { await composioChanged() } }
        .kithSheet(isPresented: $addingNode) { SetupTerminalView(backend: nil, step: .node) { addingNode = false } }
        #if DEBUG
        .task {
            // `-kithDemoScreens installed` opens the Installed list; `extensions` stays on the page.
            if DemoScreens.name == "installed" { route = .installedConnectors }
            // The catalogue page ends below the Connectors rows; this shows the Skills rows of the same load.
            if DemoScreens.name == "extensions-skills" { route = .skills }
            // The Connectors page ends on the "Composio apps" row, so its whole title shows.
            if DemoScreens.name == "extensions-connectors" { route = .connectors }
            // The Apps page of the Composio demo: connected, signed-out and plain rows, with more to load.
            if DemoScreens.name == "composio-apps" { route = .apps }
            // The Chat apps page behind the last Extensions row.
            if DemoScreens.name == "chat-apps" { route = .chatApps }
        }
        #endif
    }

    private func go(_ next: ExtensionsRoute?) { route = next }

    /// A Composio app was connected, signed in again, given or disconnected: every list that shows it reads again.
    private func composioChanged() async {
        await composio.load(search: composio.query, model)
        await model.refreshPlugins()
        await loadAvailable()
    }

    private func loadAvailable() async {
        #if DEBUG
        if DemoScreens.active {
            if ConnectorsDemo.on { ConnectorsDemo.seed(model); available = ConnectorsDemo.available }
            return
        }
        #endif
        if let rows = try? await model.ready().kithConnectorsAvailable() { available = rows }
    }

    // MARK: the page

    /// The catalogue (B1): the computer's name, one summary row for what is installed, search, then Agents,
    /// Connectors and Skills to add, Make your own and Chat apps. Keys live in You › Keys and accounts; the footer says so.
    private var page: some View {
        InnerPage("Extensions", root: back == nil, back: back) {
            TileIcon(systemName: "puzzlepiece.extension", size: 36)
        } context: {
            contextLine
        } content: {
            searchField
            catalogue
            if let error { PageErrorLine(error) }
            if query.isEmpty { chatApps }
        }
        .summary { installedSummary }
        .navigationDestination(item: $route) { subpage($0) }
        // An app opened from the search's Apps section; once Apps is pushed it shows the page itself.
        .navigationDestination(item: Binding(get: { route == nil ? composio.managing : nil }, set: { composio.managing = $0 })) { app in
            ComposioManageSheet(app: app, back: "Extensions") { Task { await composioChanged() } }
        }
    }

    /// "5 installed · Connectors and skills", with the first logos stacked; opens Installed.
    private var installedSummary: some View {
        let count = model.installedConnectors.count + model.installedSkills.count
        return SummaryRow(primary: "\(count) installed", secondary: "Connectors and skills", action: { go(.installedConnectors) }) {
            ForEach(model.installedConnectors.prefix(3)) { c in
                Group {
                    if c.kind == "composio" {
                        AppLogo(url: c.logo, name: c.name, size: 24)
                    } else {
                        ServiceLogo(website: nil, name: c.name, registryName: c.registryName, size: 24)
                    }
                }
                .overlay(RoundedRectangle(cornerRadius: 24 * 0.26, style: .continuous).stroke(Palette.background, lineWidth: 2))
            }
        }
        .accessibilityLabel("\(count) installed, connectors and skills")
    }

    /// Chat apps sit last: one row to the page that links a Telegram, Discord or Slack account.
    private var chatApps: some View {
        PageSection("Chat apps") {
            PageGrid {
                PageRow(title: "Link a chat app", subtitle: "Telegram, Discord or Slack", trailing: .chevron, open: { go(.chatApps) }) {
                    TileIcon(systemName: "bubble.left.and.bubble.right")
                }
            }
        }
    }

    /// Searching shows every match; browsing shows a few of each with See all.
    private var preview: Int {
        #if DEBUG
        // The end-of-page shot: one row of each, so Chat apps and the footer fit on screen.
        if DemoScreens.name == "extensions-end" { return 1 }
        #endif
        return query.isEmpty ? 4 : .max
    }

    @ViewBuilder private var catalogue: some View {
        if !agents.isEmpty, preview > 1 {
            PageSection("Engines", accessory: { if query.isEmpty { PageSeeAll { go(.agents) } } }) {
                PageCardCarousel {
                    ForEach(agents.prefix(query.isEmpty ? 6 : agentLimit)) { b in
                        AgentCard(backend: b, width: PageLayout.carouselCardWidth) { agent = b }
                    }
                }
            }
        }
        PageSection("Connectors", accessory: { if query.isEmpty { PageSeeAll { go(.connectors) } } }) {
            if loadingConnectors {
                PageSkeleton(rows: 3)
            } else if connectors.isEmpty {
                PageEmptyLine(query.isEmpty ? "Couldn't load connectors." : "No connectors match “\(query)”.")
            }
            // Apps through Composio close the list; a search shows them as their own section instead.
            PageGrid {
                if !loadingConnectors { ForEach(connectors.visible.prefix(preview)) { c in connectorRow(c) } }
                if query.isEmpty { ComposioEntryRow(catalog: composio) { go(.apps) } }
            }
        }
        if !query.isEmpty, composio.configured, composio.query == query {
            ComposioSearchSection(catalog: composio, available: available) { go(.apps) }
        }
        PageSection("Skills", accessory: { if query.isEmpty { PageSeeAll { go(.skills) } } }) {
            if loadingSkills {
                PageSkeleton(rows: 2)
            } else if shownSkills.isEmpty {
                PageEmptyLine(query.isEmpty ? "Couldn't load skills." : "No skills match “\(query)”.")
            } else {
                PageGrid {
                    ForEach(shownSkills.prefix(query.isEmpty ? min(3, preview) : .max)) { s in skillRow(s) }
                }
            }
        }
        if query.isEmpty {
            PageGrid {
                PageRow(title: "Make your own", subtitle: "A connector or a skill", trailing: .chevron, open: { go(.make) }) {
                    TileIcon(systemName: "square.and.pencil")
                }
            }
        }
    }

    private func connectorRow(_ c: MarketConnector) -> some View {
        let line = SubtitleRule.variants(c.description ?? c.name)
        return PageRow(title: c.title, subtitle: line.text, shorter: line.shorter,
                trailing: c.installed ? .done(label: "Added") : .pill("Add", action: { installing = c }), whenNothingFits: .hide) {
            ServiceLogo(website: c.website, name: c.title, registryName: c.name)
        }
    }

    private func skillRow(_ s: MarketSkill) -> some View {
        let added = s.installed || model.installedSkills.contains { $0.id == s.source.lowercased() }
        let line = SubtitleRule.variants(s.description)
        return PageRow(title: s.name, subtitle: line.text, shorter: line.shorter,
                       trailing: busySkill == s.source ? .busy : added ? .done(label: "Added") : .pill("Add", action: { addSkill(s) }), whenNothingFits: .hide,
                       open: { viewingSkill = SkillRef(s, installed: added) }) {
            SkillGlyph()
        }
    }

    /// The computer's name; a menu to switch computers when there are several.
    @ViewBuilder private var contextLine: some View {
        if let computer, computers.count > 1 {
            PageContextMenu(text: model.hostName) {
                ForEach(computers, id: \.id) { option in
                    Button(option.label) { computer.wrappedValue = option.id }
                }
            }
            .accessibilityLabel("Computer: \(model.hostName)")
        } else {
            PageContextLine(model.hostName)
        }
    }

    // MARK: Add and Installed pages

    @ViewBuilder private func subpage(_ route: ExtensionsRoute) -> some View {
        switch route {
        case .installedConnectors, .installedSkills:
            InstalledView(focus: .all)
        case .agents:
            addPage("Engines", icon: "sparkles") { agentsContent }
        case .connectors:
            addPage("Connectors", icon: "point.3.connected.trianglepath.dotted") { connectorsContent }
        case .skills:
            addPage("Skills", icon: "book.pages") { skillsContent }
        case .make:
            addPage("Make your own", icon: "square.and.pencil", searching: false) { makeContent }
        case .apps:
            ComposioAppsScreen(catalog: composio, available: available, initialSearch: query)
        case .chatApps:
            ChatAppsPage(store: model)
        }
    }

    private func addPage<Content: View>(_ title: String, icon: String, searching: Bool = true, @ViewBuilder content: () -> Content) -> some View {
        InnerPage(title, back: "Extensions") {
            TileIcon(systemName: icon, size: 36)
        } context: {
            PageContextLine(model.hostName)
        } content: {
            if searching { searchField }
            content()
            if let error { PageErrorLine(error) }
        }
    }

    @ViewBuilder private var agentsContent: some View {
        if agents.isEmpty {
            PageSection("Engines") { PageEmptyLine(query.isEmpty ? "No engines to add." : "No engines match “\(query)”.") }
        } else {
            PageSection(query.isEmpty ? "Engines" : "Engines matching “\(query)”") {
                if model.hello?.backends.contains(where: \.needsNode) == true {
                    NodeNotice { addingNode = true }
                }
                LazyVGrid(columns: [GridItem(.adaptive(minimum: PageLayout.carouselCardWidth), spacing: 10)], spacing: 10) {
                    ForEach(agents.prefix(agentLimit)) { b in agentCard(b) }
                }
                if agents.count > agentLimit {
                    Button("Load more engines") {
                        withAnimation(Motion.fade) { agentLimit += 10 }
                    }
                    .buttonStyle(SecondaryButtonStyle())
                    .frame(maxWidth: .infinity)
                }
            }
        }
    }

    @ViewBuilder private var connectorsContent: some View {
        PageSection("Connectors") {
            if loadingConnectors {
                PageSkeleton()
            } else if connectors.isEmpty {
                PageEmptyLine(query.isEmpty ? "Couldn't load connectors." : "No connectors match “\(query)”.")
            } else {
                PageGrid {
                    ForEach(connectors.visible) { c in connectorRow(c) }
                }
                if connectors.hasHiddenItems || connectorCursor != nil {
                    Button("Load more connectors") { Task { await loadMoreConnectors() } }
                        .buttonStyle(SecondaryButtonStyle())
                        .disabled(loadingMore)
                        .frame(maxWidth: .infinity)
                }
            }
        }
        if query.isEmpty {
            PageGrid { ComposioEntryRow(catalog: composio) { go(.apps) } }
        }
        PageFooter("Connectors come from the official MCP Registry, apps through Composio. Everything installs on \(model.hostName).")
    }

    @ViewBuilder private var skillsContent: some View {
        PageSection("Skills") {
            if loadingSkills {
                PageSkeleton()
            } else if shownSkills.isEmpty {
                PageEmptyLine(query.isEmpty ? "Couldn't load skills." : "No skills match “\(query)”.")
            } else {
                PageGrid {
                    ForEach(shownSkills) { s in skillRow(s) }
                }
            }
        }
        PageFooter("Skills come from Anthropic. Everything installs on \(model.hostName).")
    }

    private func addSkill(_ s: MarketSkill) {
        busySkill = s.source
        Task {
            do { try await model.installSkill(source: s.source) } catch { self.error = error.localizedDescription }
            busySkill = nil
        }
    }

    @ViewBuilder private var makeContent: some View {
        PageSection("Make your own") {
            PageGrid {
                PageRow(title: "Custom connector", subtitle: "Any MCP server: a command or a URL", trailing: .pill("New", action: { addingConnector = true })) {
                    TileIcon(systemName: "point.3.connected.trianglepath.dotted")
                }
                PageRow(title: "Your own skill", subtitle: "Write instructions a bot can follow", trailing: .pill("New", action: { writingSkill = true })) {
                    TileIcon(systemName: "square.and.pencil")
                }
            }
        }
    }

    private var searchField: some View {
        HStack(spacing: 10) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.secondary)
            TextField("Search engines, connectors and skills", text: $search)
                .textFieldStyle(.plain)
                .plainTextInput()
                .onSubmit { searchToken += 1; Task { await loadConnectors(); await composio.load(search: query, model) } }
                .onChange(of: search) { agentLimit = 10 }
            if !search.isEmpty {
                Button { search = ""; searchToken += 1; Task { await loadConnectors() } } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(Palette.tertiary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .padding(.horizontal, 14)
        .frame(height: 38)
        .background(Palette.bubbleAgent, in: Capsule())
    }

    private func agentCard(_ b: Backend) -> some View {
        AgentCard(backend: b) { agent = b }
    }

    private func loadConnectors() async {
        let request = UUID()
        connectorRequest = request
        connectorQuery = query
        loadingConnectors = true
        loadingMore = false
        defer { if connectorRequest == request { loadingConnectors = false } }
        #if DEBUG
        if ConnectorsDemo.on {
            connectors.replace(with: ConnectorsDemo.catalogue)
            connectorCursor = nil
            return
        }
        #endif
        do {
            let page = try await model.marketConnectors(search: connectorQuery)
            guard !Task.isCancelled, connectorRequest == request else { return }
            connectors.replace(with: page.items)
            connectorCursor = page.next
            error = nil
        } catch {
            guard !Task.isCancelled, connectorRequest == request else { return }
            connectors.replace(with: [])
            connectorCursor = nil
            self.error = error.localizedDescription
        }
    }

    private func loadMoreConnectors() async {
        guard !loadingMore, !loadingConnectors else { return }
        if connectors.hasHiddenItems {
            withAnimation(Motion.fade) { connectors.revealMore() }
            return
        }
        guard let cursor = connectorCursor else { return }
        let request = connectorRequest
        loadingMore = true
        defer { if connectorRequest == request { loadingMore = false } }
        do {
            let page = try await model.marketConnectors(search: connectorQuery, cursor: cursor)
            guard !Task.isCancelled, connectorRequest == request else { return }
            withAnimation(Motion.fade) {
                connectors.append(page.items)
                connectors.revealMore()
            }
            connectorCursor = page.next
            error = nil
        } catch {
            guard !Task.isCancelled, connectorRequest == request else { return }
            self.error = error.localizedDescription
        }
    }

}
