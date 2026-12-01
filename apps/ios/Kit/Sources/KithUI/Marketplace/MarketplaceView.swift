import KithKit
import SwiftUI

/// Where Extensions can go from its page.
enum ExtensionsRoute: Hashable {
    case installedConnectors, installedSkills, agents, connectors, skills, make
}

/// The Marketplace (Grok Bot's layout): one page of agents, connectors and
/// skills for the bots on one computer (the store in the environment). Installing happens on that
/// computer; each bot turns connectors and skills on in its settings.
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
    /// Agents shown before "Load more agents".
    @State private var agentLimit = 10
    @State private var route: ExtensionsRoute?
    /// `kithConnectorsAvailable`: how many agents hold the connectors, for the Installed row.
    @State private var available: [KithAvailableConnector]?
    @Environment(\.dismissModal) private var dismiss

    private let computers: [(id: ComputerID, label: String)]
    private let computer: Binding<ComputerID>?

    /// Each computer has its own marketplace; with `computer` set and more than one computer,
    /// the header switches between them (the caller swaps the `BotStore`).
    public init(computers: [(id: ComputerID, label: String)] = [], computer: Binding<ComputerID>? = nil) {
        self.computers = computers
        self.computer = computer
    }

    private var query: String { search.trimmingCharacters(in: .whitespaces) }

    private var agents: [Backend] {
        let all = (model.hello?.backends ?? []).filter { $0.available || $0.installed == true || $0.curated == true }
        return query.isEmpty ? all : all.filter { $0.name.localizedCaseInsensitiveContains(query) }
    }

    private var shownSkills: [MarketSkill] {
        query.isEmpty ? skills : skills.filter { $0.name.localizedCaseInsensitiveContains(query) || $0.description.localizedCaseInsensitiveContains(query) }
    }

    private var connectorCount: Int { model.installedConnectors.count }

    private var connectorsLine: String {
        guard connectorCount > 0 else { return "None yet" }
        guard let available else { return "\(connectorCount) installed" }
        return "\(available.reduce(0) { $0 + $1.connected.count }) across your agents"
    }

    private var skillsLine: String {
        model.installedSkills.isEmpty ? "None yet" : "\(model.installedSkills.count) added in the app · agents also keep their own"
    }

    public var body: some View {
        ZStack {
            if let route {
                subpage(route).transition(.move(edge: .trailing).combined(with: .opacity))
            } else {
                page.transition(.move(edge: .leading).combined(with: .opacity))
            }
        }
        .background(Palette.background)
        .task {
            await model.refreshPlugins()
        }
        .task { await loadAvailable() }
        // Picks up CLIs installed or signed in outside Kith.
        .task { await model.refreshBackends() }
        .task { await loadConnectors() }
        .task {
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
        .kithSheet(isPresented: $addingNode) { SetupTerminalView(backend: nil, step: .node) { addingNode = false } }
        #if DEBUG
        .task {
            // `-kithDemoScreens installed` opens the Installed list; `extensions` stays on the page.
            if DemoScreens.name == "installed" { route = .installedConnectors }
        }
        #endif
    }

    private func go(_ next: ExtensionsRoute?) { withAnimation(Motion.layout) { route = next } }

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

    /// Installed, then Add (v52). Credentials live in You › Keys and accounts; the footer says so.
    private var page: some View {
        PageScroll {
            header
            PageSection("Installed") {
                PageGrid {
                    PageRow(title: "Connectors", subtitle: connectorsLine, trailing: .chevron, open: { go(.installedConnectors) }) {
                        TileIcon(systemName: "puzzlepiece.extension")
                    }
                    PageRow(title: "Skills", subtitle: skillsLine, trailing: .chevron, open: { go(.installedSkills) }) { SkillGlyph() }
                }
            }
            PageSection("Add") {
                PageGrid {
                    PageRow(title: "Agents", subtitle: "Claude Code, Codex, Gemini and more", trailing: .chevron, open: { go(.agents) }) {
                        if let builder = model.bots.values.first(where: { $0.hqAgent == "builder" }) {
                            CharacterAvatar(bot: builder, size: 46, animated: false)
                        } else {
                            TileIcon(systemName: "person.crop.circle")
                        }
                    }
                    // Composio's apps are under Connectors, where its key is set up too.
                    PageRow(title: "Connectors", subtitle: "Notion, GitHub, Gmail and more", trailing: .chevron, open: { go(.connectors) }) {
                        TileIcon(systemName: "plus")
                    }
                    PageRow(title: "Skills", subtitle: "", trailing: .chevron, open: { go(.skills) }) { SkillGlyph() }
                    PageRow(title: "Make your own", subtitle: "", trailing: .chevron, open: { go(.make) }) {
                        TileIcon(systemName: "square.and.pencil")
                    }
                }
            }
            if let error { PageErrorLine(error) }
            PageFooter("Credentials moved to Keys and accounts.")
        }
        .overlay(alignment: .topTrailing) {
            // dismissModal slides the sheet away; clearing the binding would cut it off.
            IconButton("Close", systemImage: "xmark") { dismiss() }
                .keyboardShortcut(.cancelAction)
                .padding(8)
        }
    }

    private var header: some View {
        IdentityHeader(name: "Extensions") {
            ComputerBadge(model.computer, size: 32)
        } context: {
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
    }

    // MARK: Add and Installed pages

    private func subpage(_ route: ExtensionsRoute) -> some View {
        Group {
            switch route {
            case .installedConnectors:
                InstalledView(focus: .connectors) { go(nil) }
            case .installedSkills:
                InstalledView(focus: .skills) { go(nil) }
            case .agents:
                addPage("Agents") { agentsContent }
            case .connectors:
                addPage("Connectors") { connectorsContent }
            case .skills:
                addPage("Skills") { skillsContent }
            case .make:
                addPage("Make your own") { makeContent }
            }
        }
    }

    private func addPage<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton { go(nil) }.keyboardShortcut(.cancelAction)
            } title: {
                Text(title).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            } trailing: {
                EmptyView()
            }
            PageScroll {
                if route != .make { searchField }
                content()
                if let error { PageErrorLine(error) }
            }
        }
    }

    @ViewBuilder private var agentsContent: some View {
        if agents.isEmpty {
            PageSection("Agents") { PageEmptyLine(query.isEmpty ? "No agents to add." : "No agents match “\(query)”.") }
        } else {
            PageSection(query.isEmpty ? "Agents" : "Agents matching “\(query)”") {
                if model.hello?.backends.contains(where: \.needsNode) == true {
                    NodeNotice { addingNode = true }
                }
                LazyVGrid(columns: [GridItem(.adaptive(minimum: PageLayout.carouselCardWidth), spacing: 10)], spacing: 10) {
                    ForEach(agents.prefix(agentLimit)) { b in agentCard(b) }
                }
                if agents.count > agentLimit {
                    Button("Load more agents") {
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
                    ForEach(connectors.visible) { c in
                        PageRow(title: c.title, subtitle: c.description ?? c.name,
                                trailing: c.installed ? .done(label: "Added") : .pill("Add", action: { installing = c })) {
                            ServiceLogo(website: c.website, name: c.title, registryName: c.name)
                        }
                    }
                }
                if connectors.hasHiddenItems || connectorCursor != nil {
                    Button(loadingMore ? "Loading…" : "Load more connectors") { Task { await loadMoreConnectors() } }
                        .buttonStyle(SecondaryButtonStyle())
                        .disabled(loadingMore)
                        .frame(maxWidth: .infinity)
                }
            }
        }
        ComposioSection(query: query, searchToken: searchToken)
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
                    ForEach(shownSkills) { s in
                        let added = s.installed || model.installedSkills.contains { $0.id == s.source.lowercased() }
                        PageRow(title: s.name, subtitle: s.description,
                                trailing: busySkill == s.source ? .busy : added ? .done(label: "Added") : .pill("Add", action: { addSkill(s) }),
                                open: { viewingSkill = SkillRef(s, installed: added) }) {
                            SkillGlyph()
                        }
                    }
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
            TextField("Search", text: $search)
                .textFieldStyle(.plain)
                .plainTextInput()
                .onSubmit { searchToken += 1; Task { await loadConnectors() } }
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
