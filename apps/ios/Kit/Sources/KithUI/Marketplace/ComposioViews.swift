import KithKit
import SwiftUI

// Apps through Composio (host/src/market/composio.rs): add a key once, connect apps with Composio's hosted
// sign-in, give them to agents, manage and disconnect them. Words are "agents"; connection ids, toolkit slugs
// and `composio-<app>` ids never reach the screen.

private let composioSite = "https://platform.composio.dev"

/// An app's logo from Composio, a letter tile until it loads.
struct AppLogo: View {
    let url: String?
    let name: String
    var size: CGFloat = 46

    var body: some View {
        AsyncImage(url: url.flatMap(URL.init(string:))) { image in
            image.resizable().scaledToFit().padding(size * 0.18)
        } placeholder: {
            Text(name.prefix(1).uppercased())
                .font(.system(size: size * 0.4, weight: .semibold))
                .foregroundStyle(Palette.secondary)
        }
        .frame(width: size, height: size)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: size * 0.28, style: .continuous))
        .accessibilityHidden(true)
    }
}

/// An agent's face by its kith name; a letter when no chat here has it.
struct ComposioAgentFace: View {
    let agent: String
    var size: CGFloat = 46
    @Environment(BotStore.self) private var model

    var body: some View {
        if let bot = model.bots.values.first(where: { $0.hqAgent == agent }) {
            CharacterAvatar(bot: bot, size: size, animated: false)
        } else {
            Text(agent.prefix(1).uppercased()).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text)
                .frame(width: size, height: size).background(Palette.bubbleAgent, in: Circle())
        }
    }
}

/// One line of text that never ends in an ellipsis: the whole sentence if it fits the width, else the most words that
/// do (cut at a word boundary, a dangling "and" or "for" dropped with it).
struct FittedLine: View {
    let text: String

    private static let dangling: Set<String> = ["and", "or", "for", "the", "of", "to", "in", "with", "a", "an", "your", "as", "on"]

    private var candidates: [String] {
        let words = text.split(separator: " ").map(String.init)
        guard words.count > 1 else { return [text] }
        var out = [text]
        for n in stride(from: words.count - 1, through: 1, by: -1) {
            guard let last = words[n - 1].last, !Self.dangling.contains(words[n - 1].lowercased()) else { continue }
            var line = words.prefix(n).joined(separator: " ")
            if ",;:-".contains(last) { line.removeLast() }
            out.append(line)
        }
        return out
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            ForEach(candidates, id: \.self) { line in
                Text(line).font(.subheadline).foregroundStyle(Palette.secondary).fixedSize(horizontal: true, vertical: false)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: Catalogue rows

/// "Apps through Composio", the last row of the Connectors section; opens the Apps page.
struct ComposioEntryRow: View {
    let catalog: ComposioCatalog
    let open: () -> Void

    var body: some View {
        PageRow(title: "Apps through Composio",
                subtitle: catalog.status != nil && !catalog.configured ? "Needs a Composio key" : "Gmail, Slack, Google Calendar and 1,000 more",
                trailing: .chevron, open: open) {
            TileIcon(systemName: "square.grid.3x3")
        }
    }
}

/// One app: Connect, Sign in, Give or the agents' faces, like the Installed rows. Tapping a connected app manages it.
struct ComposioAppRow: View {
    let app: ComposioApp
    let available: [KithAvailableConnector]?
    let catalog: ComposioCatalog

    private var holders: [String]? { available?.holders(of: app.connectorId) }

    var body: some View {
        let state = app.state
        HStack(spacing: 12) {
            Button { state == .notConnected ? connect(pick: true) : (catalog.sheet = .manage(app)) } label: {
                HStack(spacing: 14) {
                    AppLogo(url: app.logo, name: app.name)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.name).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                        if state == .signedOut {
                            Text("Signed out").font(.subheadline).foregroundStyle(Palette.warning).lineLimit(1)
                        } else {
                            FittedLine(text: ComposioWords.firstSentence(app.description))
                        }
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Spacer(minLength: 8)
            switch state {
            case .notConnected: FixPill(label: "Connect") { connect(pick: true) }
            case .signedOut: FixPill(label: "Sign in") { connect(pick: false) }
            case .connected:
                if let who = holders {
                    if who.isEmpty { FixPill(label: "Give") { catalog.sheet = .give(app) } } else { FaceStack(agents: who) }
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
    }

    private func connect(pick: Bool) { catalog.sheet = .connect(app, pick: pick) }
}

/// The catalogue search's "Apps" section: at most 4 matches and See all.
struct ComposioSearchSection: View {
    let catalog: ComposioCatalog
    let available: [KithAvailableConnector]?
    let seeAll: () -> Void

    var body: some View {
        PageSection("Apps", accessory: { PageSeeAll(action: seeAll) }) {
            if catalog.loading {
                PageSkeleton(rows: 2)
            } else if catalog.page.items.isEmpty {
                PageEmptyLine(catalog.error.map { "Couldn't load apps. \($0)" } ?? "No apps match “\(catalog.query)”.")
            } else {
                PageGrid {
                    ForEach(catalog.page.items.prefix(4)) { app in ComposioAppRow(app: app, available: available, catalog: catalog) }
                }
            }
        }
    }
}

// MARK: Apps page

/// Extensions › Apps: the Composio catalogue, one row per app; with no key, the card that asks for one.
struct ComposioAppsScreen: View {
    let catalog: ComposioCatalog
    let available: [KithAvailableConnector]?
    let back: () -> Void
    @Environment(BotStore.self) private var model
    @State private var search: String

    init(catalog: ComposioCatalog, available: [KithAvailableConnector]?, initialSearch: String, back: @escaping () -> Void) {
        self.catalog = catalog
        self.available = available
        self.back = back
        _search = State(initialValue: initialSearch)
    }

    private var query: String { search.trimmingCharacters(in: .whitespaces) }

    var body: some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton(action: back).keyboardShortcut(.cancelAction)
            } title: {
                Text("Apps").font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            } trailing: {
                if catalog.configured { IconButton("Composio key", systemImage: "key") { catalog.sheet = .key } }
            }
            PageScroll {
                if catalog.configured { searchField }
                content
                PageFooter("Apps sign in through Composio. Tools run on \(model.hostName).")
            }
        }
        .background(Palette.background)
        .task { await catalog.load(search: query, model) }
    }

    @ViewBuilder private var content: some View {
        if catalog.status != nil, !catalog.configured {
            setUp
        } else if catalog.loading {
            PageSkeleton(rows: 5)
        } else if let error = catalog.error, catalog.page.items.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                PageErrorLine("Couldn't load apps. \(error)")
                Button("Try again") { Task { await catalog.load(search: query, model) } }.buttonStyle(SecondaryButtonStyle())
            }
        } else if catalog.page.items.isEmpty {
            PageEmptyLine(query.isEmpty ? "No apps to show." : "No apps match “\(query)”.")
        } else {
            PageGrid {
                ForEach(catalog.page.items) { app in ComposioAppRow(app: app, available: available, catalog: catalog) }
            }
            if catalog.page.next != nil {
                Button(catalog.loadingMore ? "Loading…" : "Load more apps") { Task { await catalog.loadMore(model) } }
                    .buttonStyle(SecondaryButtonStyle())
                    .disabled(catalog.loadingMore)
                    .frame(maxWidth: .infinity)
            }
            if let error = catalog.error { PageErrorLine(error) }
        }
    }

    /// No key yet: the logo, the site, and one card with the one button.
    private var setUp: some View {
        VStack(spacing: 14) {
            AppLogo(url: nil, name: "Composio", size: 64)
            if let url = URL(string: catalog.status?.keyUrl ?? composioSite) ?? URL(string: composioSite) {
                WebLink("platform.composio.dev", url: url).font(.subheadline)
            }
            VStack(alignment: .leading, spacing: 12) {
                Text("Connect Gmail, Slack and 1,000 more apps. Composio needs an API key from you.").foregroundStyle(Palette.text)
                Button("Add key") { catalog.sheet = .key }.buttonStyle(PrimaryButtonStyle())
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .padding(.top, 20)
    }

    private var searchField: some View {
        HStack(spacing: 10) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.secondary)
            TextField("Search apps", text: $search)
                .textFieldStyle(.plain)
                .plainTextInput()
                .onSubmit { Task { await catalog.load(search: query, model) } }
            if !search.isEmpty {
                Button { search = ""; Task { await catalog.load(search: "", model) } } label: {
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
}

// MARK: Sheets the rows open

extension View {
    /// The sheets a Composio row opens (connect, give, manage, key). `changed` runs after any of them changed the apps.
    func composioSheets(_ catalog: ComposioCatalog, changed: @escaping () -> Void) -> some View {
        modifier(ComposioSheets(catalog: catalog, changed: changed))
    }
}

private struct ComposioSheets: ViewModifier {
    @Bindable var catalog: ComposioCatalog
    let changed: () -> Void
    @Environment(BotStore.self) private var model

    func body(content: Content) -> some View {
        content.kithSheet(item: $catalog.sheet) { sheet in
            switch sheet {
            case .key:
                ComposioKeySheet(status: catalog.status) { new in
                    Task { await catalog.keyChanged(new, model); changed() }
                }
            case .connect(let app, let pick):
                ComposioConnectSheet(app: app, picker: pick) { changed() }
            case .give(let app):
                GiveConnectorSheet(connector: app.connectorId, name: app.name, verb: "connected")
                    .onDisappear { changed() }
            case .manage(let app):
                ComposioManageSheet(app: app, changed: changed)
            }
        }
    }
}

// MARK: Key

/// Paste (or remove) the Composio API key; the host checks it with Composio first.
struct ComposioKeySheet: View {
    let status: ComposioStatus?
    let done: (ComposioStatus) -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var key = ""
    @State private var saving = false
    @State private var removing = false
    @State private var error: String?
    /// Who holds the apps, read when the sheet opens, to say who loses what on Remove.
    @State private var available: [KithAvailableConnector]?

    private var trimmed: String { key.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Composio") {
                if saving {
                    Spinner()
                } else {
                    IconButton("Save", systemImage: "checkmark") { save(trimmed) }.disabled(trimmed.isEmpty)
                }
            }
            form
        }
        .background(Palette.background)
        .task { await loadHolders() }
        .kithDialog("Remove the Composio key?", isPresented: $removing, message: removeMessage) {
            [DialogAction("Remove key", destructive: true) { save("") }]
        }
    }

    private var apps: [InstalledConnector] { model.installedConnectors.filter { $0.kind == "composio" } }

    private var removeMessage: String {
        let agents = Set(apps.flatMap { available?.holders(of: $0.id) ?? [] })
            .map { agent in model.bots.values.first { $0.hqAgent == agent }?.name ?? agent }.sorted()
        return ComposioWords.removeKeyMessage(agents: agents, apps: apps.map(\.name))
    }

    private func loadHolders() async {
        #if DEBUG
        if ConnectorsDemo.on { available = ConnectorsDemo.available; return }
        #endif
        if let rows = try? await model.ready().kithConnectorsAvailable() { available = rows }
    }

    private var form: some View {
        CardForm {
            CardSection(
                "Composio API key",
                footer: "Composio signs in to apps for your agents. The key stays on \(model.hostName)."
            ) {
                SecureField("API key", text: $key, prompt: Text(status?.configured == true ? "Saved (paste to replace)" : "ak_…"))
                    .plainTextInput()
                if let url = URL(string: status?.keyUrl ?? composioSite) ?? URL(string: composioSite) {
                    WebLink("Get a key at platform.composio.dev", url: url).font(.footnote)
                }
            }
            if status?.configured == true {
                CardSection {
                    Button("Remove key", role: .destructive) { removing = true }
                        .buttonStyle(.plain)
                        .foregroundStyle(Palette.danger)
                        .disabled(saving)
                }
            }
            if let error {
                CardSection { Text(error).foregroundStyle(Palette.danger) }
            }
        }
        .textFieldStyle(.plain)
    }

    private func save(_ key: String) {
        guard !saving else { return }
        saving = true
        error = nil
        Task {
            defer { saving = false }
            do {
                let new = try await model.ready().setComposioKey(key)
                // A removed key takes the apps with it: read the installed list again before the screens do.
                await model.refreshPlugins()
                done(new)
                dismiss()
            } catch {
                self.error = key.isEmpty ? error.localizedDescription : "Composio didn't accept this key: \(error.localizedDescription)"
            }
        }
    }
}
