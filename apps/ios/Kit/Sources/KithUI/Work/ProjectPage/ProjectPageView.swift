import KithKit
import SwiftUI

/// Where a block's link or a menu item pushes from the project page.
private enum ProjectPageLink: Hashable {
    case room(computer: ComputerID, topic: String)
    case project(String)
    case allTopics
}

/// The owner's page of a project bound to a kind, drawn from the host's answer (the designer's project page): Waiting on
/// you, the kind's sections in its order, Topics, a footer the app builds, and the box. `page` is nil while the first
/// answer is out: the bar and a skeleton draw, and Topics draw for real from Work. Kith draws the page; no layout comes
/// from the flow.
struct ProjectPageView: View {
    let projectId: String
    let sources: [WorkSource]
    let page: HostContract.ProjectPage?
    /// The computer whose answer this is; nil while loading.
    let computerId: ComputerID?
    /// The answer is a held one: the computer could not be read.
    let offline: Bool
    /// The kind's word, from the answer or from Work while loading.
    let kindTitle: String
    /// Work knows the project is bound but the computer could not be read: its name, for one line under Topics.
    var unreachable: String?
    let refresh: () async -> Void
    var onOpenChat: ((_ computer: ComputerID, _ chat: String) -> Void)?
    @State private var askSheet: AskSheetRequest?
    @State private var link: ProjectPageLink?
    @State private var composer: ProjectComposer?
    @Environment(\.openURL) private var openURL
    @Environment(\.dynamicTypeSize) private var typeSize

    private var source: WorkSource? { sources.first { $0.id == computerId } ?? sources.first }
    private var snapshots: [WorkSnapshot] { sources.map(\.snapshot) }
    private var name: String { page?.project.name ?? WorkBoard.project(projectId, snapshots).name }

    var body: some View {
        let all = WorkBoard.project(projectId, snapshots)
        let members = ProjectPageRules.members(owner: page?.agent, topics: all.groups.flatMap(\.entries))
        let asks = ProjectAsks.items(projectId: projectId, snapshots: snapshots,
                                     cards: FeedAskCards.cards(computers: WorkSource.askSources(sources).map(\.computer)))
        WorkPageScroll {
            WaitingOnYouSection(items: asks, sources: sources) { askSheet = AskSheetRequest() }
            if let page {
                if let note = page.note { Text(note).font(.footnote).foregroundStyle(Palette.muted) }
                ForEach(ProjectPageRules.drawn(page.sections), id: \.id) { section in
                    ProjectPageSectionView(section: section, filler: page.agent, source: source, offline: offline,
                                           context: context, retry: refresh)
                        .transition(.opacity)
                }
            } else if unreachable == nil {
                ProjectPageSkeleton()
            }
            ProjectTopicsSection(projectId: projectId, sources: sources) { link = .allTopics }
            if let unreachable {
                Text("Couldn\u{2019}t reach \(unreachable).").font(.footnote).foregroundStyle(Palette.negative)
            }
            if let page {
                ProjectPageFooter(text: ProjectPageRules.footer(kind: page.kind.title, agent: ownerName(page.agent), when: page.when))
            }
        }
        #if DEBUG
        // `-kithDemoScreens work-release-end`: the shot of Topics, the footer and the box.
        .defaultScrollAnchor(DemoScreens.name == "work-release-end" ? .bottom : .top)
        #endif
        .animation(Motion.fade, value: page)
        .refreshable { await refresh() }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let composer {
                ProjectPageDock(composer: composer, project: name, source: source, members: members) { chat in open(chat: chat) }
            }
        }
        .background {
            ZStack(alignment: .top) {
                Palette.background.ignoresSafeArea()
                SkyBackground(.header)
            }
        }
        .navigationTitle(name)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) { bar(members: members) }
            ToolbarItem(placement: .topBarTrailing) { menu }
        }
        .toolbar(.visible, for: .navigationBar)
        .askSheet($askSheet, sources: WorkSource.askSources(sources))
        .navigationDestination(item: $link) { destination in
            switch destination {
            case let .room(computer, topic):
                if let store = sources.first(where: { $0.id == computer })?.store { RoomScreen(store: store, topicId: topic) }
            case let .project(id):
                ProjectRouteView(projectId: id, sources: sources, onOpenChat: onOpenChat).id(id)
            case .allTopics:
                WorkProjectView(projectId: projectId, sources: sources)
            }
        }
        .onAppear { if composer == nil { composer = source?.composer(project: projectId, owner: page?.agent) } }
        .onChange(of: page?.agent) { composer = source?.composer(project: projectId, owner: page?.agent) }
    }

    // MARK: Bar

    /// The project's name over the kind's word, with up to three agent faces before it (dropped at accessibility sizes).
    private func bar(members: [String]) -> some View {
        let faces = typeSize.isAccessibilitySize ? [] : members
        return VStack(spacing: 1) {
            Text(name).font(.headline).foregroundStyle(Palette.text).lineLimit(1)
            HStack(spacing: 6) {
                if !faces.isEmpty, let source {
                    HStack(spacing: -4) {
                        ForEach(faces, id: \.self) { agent in
                            source.face(agent, size: BlockMetrics.sourceFace).frame(width: 16, height: 16)
                                .shadow(color: .black.opacity(0.12), radius: 2, y: 1)
                        }
                    }
                }
                Text(kindTitle).font(.caption).foregroundStyle(Palette.muted)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(ProjectPageRules.spoken(project: name, kind: kindTitle, members: members.map { agentName($0) })))
    }

    private var menu: some View {
        Menu {
            Button { link = .allTopics } label: { Label("All topics", systemImage: "list.bullet") }
            if let agent = page?.agent, let computerId, let chat = source?.bot(agent)?.id, onOpenChat != nil {
                Button { onOpenChat?(computerId, chat) } label: {
                    Label("Message \(agentName(agent))", systemImage: "bubble.left")
                }
            }
        } label: {
            Image(systemName: "ellipsis").foregroundStyle(Palette.text)
        }
        .accessibilityLabel(Text("More"))
    }

    // MARK: Words and links

    private func agentName(_ agent: String) -> String { source?.bot(agent)?.name ?? agent }

    private func ownerName(_ agent: String?) -> String? { agent.map(agentName) }

    private func open(chat: String) {
        if let computerId { onOpenChat?(computerId, chat) }
    }

    /// A block's tap: a topic opens its room, a project its page, an agent its chat, a web link the browser.
    private var context: BlockContext {
        BlockContext(now: .now, onOpen: { target in
            switch target.to {
            case .topic:
                if let ref = target.ref, let computerId { link = .room(computer: computerId, topic: ref) }
            case .project, .page:
                if let ref = target.ref { link = .project(ref) }
            case .agent:
                if let ref = target.ref, let computerId, let chat = source?.bot(ref)?.id { onOpenChat?(computerId, chat) }
            case .url:
                if let href = target.href, let url = URL(string: href), url.scheme == "https" { openURL(url) }
            case .person, .file, .unknown:
                break
            }
        }, agentColor: { agent in agent.flatMap { source?.bot($0)?.avatarColor } })
    }
}
