import KithKit
import SwiftUI

/// Where a topic's room opens from: a topic divider in the chat, a Work row.
struct RoomRoute: Hashable, Identifiable {
    let topicId: String
    var id: String { topicId }
}

/// A topic's room on one computer, with its own store in the environment (Work spans computers, so it passes the one
/// the topic lives on).
public struct RoomScreen: View {
    let store: BotStore
    let topicId: String

    public init(store: BotStore, topicId: String) {
        self.store = store
        self.topicId = topicId
    }

    public var body: some View {
        RoomView(topicId: topicId, room: store.roomStore(topic: topicId)).environment(store)
    }
}

/// The topic page: everything said about one thing, across agents and threads, nothing folded (designer 12-01). Its box
/// is tagged with one agent; a send starts Kai's own thread with that agent inside this topic.
struct RoomView: View {
    let topicId: String
    @State var room: RoomStore
    @Environment(BotStore.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var following = true
    /// Long replies the reader opened, by entry id.
    @State private var opened: Set<String> = []

    init(topicId: String, room: RoomStore) {
        self.topicId = topicId
        _room = State(initialValue: room)
    }

    private var topic: WorkTopic? { model.work.items[topicId] }

    /// What the host listed plus what arrived live while the room was open.
    private var entries: [Entry] {
        let held = Set(room.entries.map(\.id))
        return room.entries + model.entries(inTopic: topicId).filter { !held.contains($0.id) }
    }

    private var names: RoomNames {
        RoomNames(agent: { model.authorName($0) }, prompters: model.promptNames)
    }

    var body: some View {
        let entries = entries
        let rows = RoomFlow.rows(entries, names: names)
        list(rows, entries: entries)
            .hidesSystemNavigationBar()
            .background { Palette.background.ignoresSafeArea() }
            .safeAreaInset(edge: .top, spacing: 0) { header }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                RoomComposer(topicId: topicId, entries: entries, topicAgents: topic?.agents ?? []) { sent in room.merge([sent]) }
            }
            .askChatHost(chat: nil)
            .task { await room.load() }
            .task { if model.work.phase == .idle { await model.work.load() } }
            // A jump to a message in this topic (a Feed post, a search result): the same primitive as a chat's.
            .focusJump(chat: topicId, model: model, entries: { self.entries }, canLoadOlder: { room.hasEarlier },
                       loadOlder: { await room.loadEarlier() }, onGone: { following = true })
    }

    private func list(_ rows: [RoomRow], entries: [Entry]) -> some View {
        var out: [ConversationRow] = []
        if room.hasEarlier {
            out.append(ConversationRow("earlier") { earlierLine(loaded: entries) })
        }
        switch room.phase {
        case .loading where entries.isEmpty:
            out.append(ConversationRow("loading") { Spinner(size: 14).frame(maxWidth: .infinity).padding(.top, 60) })
        case .failed(let why) where entries.isEmpty:
            out.append(ConversationRow("failed") {
                Text(why).kithText(.secondary).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity).padding(.top, 60)
            })
        default:
            if rows.isEmpty {
                out.append(ConversationRow("empty") {
                    Text("Nothing here yet.").kithText(.secondary).foregroundStyle(Palette.muted).frame(maxWidth: .infinity).padding(.top, 60)
                })
            }
        }
        for row in rows {
            out.append(ConversationRow(row.id) { rowView(row) })
        }
        let focus = model.focusEntry.flatMap { $0.chat == topicId ? $0.entry : nil }.flatMap { entry in rows.first { $0.holds(entry: entry) }?.id }
        return ConversationList(rows: out, following: $following, keepPlace: opened.count, focus: focus, focused: {
            if model.focusEntry?.chat == topicId { model.focusEntry = nil }
        }, nearTop: {
            Task { await room.loadEarlier() }
        })
    }

    /// "Earlier · 14 more": the page before the oldest message held.
    private func earlierLine(loaded: [Entry]) -> some View {
        let held = loaded.filter { ($0.kind == "user" || $0.kind == "agent") && $0.isChat }.count
        let left = topic.map { max(0, $0.msgCount - held) } ?? 0
        return Button {
            Task { await room.loadEarlier() }
        } label: {
            Text(left > 0 ? "Earlier · \(left) more" : "Earlier")
                .kithText(.secondary).foregroundStyle(Palette.muted)
                .frame(maxWidth: .infinity, minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityHint("Shows earlier messages")
    }

    @ViewBuilder private func rowView(_ row: RoomRow) -> some View {
        switch row {
        case .day(let date):
            TimeSeparator(date: date, dayOnly: true)
        case .prompt(_, let who, let text, _):
            PromptLine(who: who, text: text, lines: nil).padding(.top, 12)
        case .user(let entry):
            ChatRow(entry: entry, groupStart: true, chat: model.bots[entry.botId])
        case .card(let entry):
            ChatRow(entry: entry, groupStart: false, chat: model.bots[entry.botId]).padding(.top, 8)
        case .agent(let run):
            RoomAgentRunView(run: run, opened: opened) { id in
                withAnimation(Motion.layout) { if !opened.insert(id).inserted { opened.remove(id) } }
            }
        }
    }

    // MARK: header

    private var header: some View {
        VStack(spacing: 6) {
            HStack(spacing: 8) {
                TopGlassButton("Back", systemImage: "chevron.left") { dismiss() }
                VStack(spacing: 2) {
                    Text(topic?.title ?? "Topic").kithText(.agentName).foregroundStyle(Palette.ink).lineLimit(1)
                    if let line = subtitle { Text(line).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(1) }
                }
                .frame(maxWidth: .infinity)
                Color.clear.frame(width: 44, height: 44)
            }
            .padding(.horizontal, KithSpacing.gutter)
            .padding(.top, 4)
            if let stops = topic?.stops, topic?.kind == .pr, !stops.isEmpty { PRStrip(stops: stops) }
        }
        .padding(.bottom, 4)
        .background(alignment: .top) {
            Palette.background.ignoresSafeArea(edges: .top)
                .overlay(alignment: .top) {
                    SkyBackground(.header)
                        .mask(alignment: .top) {
                            LinearGradient(stops: [.init(color: .black, location: 0.7), .init(color: .clear, location: 1)],
                                           startPoint: .top, endPoint: .bottom)
                        }
                }
                .clipped()
                .ignoresSafeArea(edges: .top)
        }
    }

    /// Who is in the room, in the order they spoke.
    private var subtitle: String? {
        var ids: [String] = []
        for e in entries where e.kind == "agent" {
            let id = e.data.author ?? e.botId
            if !ids.contains(id) { ids.append(id) }
        }
        for id in topic?.agents ?? [] where !ids.contains(id) { ids.append(id) }
        let names = ids.map { model.authorName($0) }
        return names.isEmpty ? nil : names.joined(separator: ", ")
    }
}

/// `#1412 ✓ #1418 ✓ #1431`: the topic's PRs, merged ones ticked.
struct PRStrip: View {
    let stops: [WorkTopic.Stop]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 10) {
                ForEach(stops, id: \.n) { stop in
                    HStack(spacing: 3) {
                        Text(verbatim: "#\(stop.n)")
                        if stop.state == "merged" { Image(systemName: "checkmark").font(.system(size: 9, weight: .bold)) }
                    }
                    .kithText(.code)
                    .foregroundStyle(stop.state == "merged" ? Palette.muted : Palette.ink)
                    .accessibilityLabel("Pull request \(stop.n)\(stop.state == "merged" ? ", merged" : "")")
                }
            }
            .padding(.horizontal, KithSpacing.gutter)
        }
        .frame(height: 24)
    }
}

/// Consecutive replies of one agent: one face and name (with `→ @to` and the time) on top, then each reply. A long
/// reply shows a short summary and "more · N lines".
struct RoomAgentRunView: View {
    let run: RoomAgentRun
    let opened: Set<String>
    let toggle: (String) -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            face
            VStack(alignment: .leading, spacing: 6) {
                head
                ForEach(run.lines) { line in lineView(line) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.top, 14)
    }

    @ViewBuilder private var face: some View {
        if let bot = model.bots[run.agent] {
            CharacterAvatar(bot: bot, size: 28, animated: false)
        } else {
            BotAvatar(portrait: CrewAvatar.asset(source: nil, id: run.agent, name: model.authorName(run.agent), isGroup: false), id: run.agent, size: 28)
        }
    }

    private var head: some View {
        HStack(spacing: 6) {
            Text(model.authorName(run.agent)).kithText(.agentName).foregroundStyle(Palette.ink)
            if let to = run.to { Text("→ @\(to)").kithText(.secondary).foregroundStyle(Palette.muted) }
            Text(run.time.formatted(.dateTime.hour(.twoDigits(amPM: .omitted)).minute(.twoDigits)))
                .kithText(.code).foregroundStyle(Palette.muted)
        }
        .lineLimit(1)
    }

    @ViewBuilder private func lineView(_ line: RoomAgentLine) -> some View {
        let open = opened.contains(line.id)
        VStack(alignment: .leading, spacing: 4) {
            if let summary = line.summary, !open {
                Text(summary).kithText(.body).foregroundStyle(Palette.ink).frame(maxWidth: .infinity, alignment: .leading)
                Button { toggle(line.id) } label: {
                    Text(OwnGist.moreTitle(lines: line.lines)).kithText(.secondary).foregroundStyle(Palette.muted)
                        .frame(minHeight: 32).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            } else {
                MarkdownText(line.text).equatable().frame(maxWidth: .infinity, alignment: .leading)
                if line.summary != nil {
                    Button { toggle(line.id) } label: {
                        Text("less").kithText(.secondary).foregroundStyle(Palette.muted).frame(minHeight: 32).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .contextActions { [MenuItem("Copy", icon: "square.on.square") { Pasteboard.copy(line.text) }] }
    }
}

/// The room's message box: one `@agent` tag (by default the agent who spoke last here), a swap by typing `@`, and a send
/// per tag. Always there, also in a room of one-shot asks: the tag names the agent that was asked.
struct RoomComposer: View {
    let topicId: String
    let entries: [Entry]
    let topicAgents: [String]
    let sent: (Entry) -> Void
    @Environment(BotStore.self) private var model
    @State private var draft = ""
    @State private var tags: [String] = []
    @State private var swapped = false
    @FocusState private var focused: Bool

    private var defaultTag: String? { RoomSend.defaultTag(entries: entries, topicAgents: topicAgents) }
    private var shownTags: [String] { tags.isEmpty ? defaultTag.map { [$0] } ?? [] : tags }
    private var from: HostContract.SendFrom? { RoomSend.root(in: entries) }
    private var canSend: Bool { !shownTags.isEmpty && from != nil && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    /// The agents who spoke in this room, in order, then the topic's.
    private var inRoom: [String] {
        var ids: [String] = []
        for e in entries where e.kind == "agent" {
            let id = e.data.author ?? e.botId
            if !ids.contains(id) { ids.append(id) }
        }
        for id in topicAgents where !ids.contains(id) { ids.append(id) }
        return ids
    }

    private var everyone: [String] {
        model.bots.values.filter { !$0.isGroup && $0.botGuest == nil && !$0.hidden }.sorted { $0.name < $1.name }.map(\.id)
    }

    /// The `@partial` being typed at the end, if any.
    private var mentionQuery: String? {
        guard let at = draft.lastIndex(of: "@") else { return nil }
        if at > draft.startIndex, !draft[draft.index(before: at)].isWhitespace { return nil }
        let query = draft[draft.index(after: at)...]
        return query.contains(where: \.isNewline) || query.count > 24 ? nil : String(query)
    }

    private var choices: [(id: String, inTopic: Bool)] {
        guard let query = mentionQuery else { return [] }
        return RoomSend.choices(inRoom: inRoom, all: everyone).filter {
            query.isEmpty || model.authorName($0.id).localizedCaseInsensitiveContains(query)
        }
    }

    private var placeholder: String {
        let names = shownTags.map { model.authorName($0) }
        return names.isEmpty ? "Message…" : "Tell \(names.joined(separator: " and "))…"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if !choices.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(choices, id: \.id) { choice in
                            Button { pick(choice.id) } label: {
                                HStack(spacing: 6) {
                                    if let bot = model.bots[choice.id] { CharacterAvatar(bot: bot, size: 18, animated: false) }
                                    VStack(alignment: .leading, spacing: 0) {
                                        Text(model.authorName(choice.id)).kithText(.secondary).foregroundStyle(Palette.ink)
                                        if choice.inTopic { Text("in this topic").font(.system(size: 10)).foregroundStyle(Palette.muted) }
                                    }
                                }
                                .padding(.horizontal, 10).padding(.vertical, 6)
                                .background(Palette.panel, in: Capsule())
                            }
                            .buttonStyle(PressScale())
                        }
                    }
                    .padding(.horizontal, 16)
                }
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            ChatDock(text: $draft, placeholder: placeholder, showsCall: false, onSend: submit, canSend: canSend,
                     showsPlus: false, focus: $focused) { tagRow }
                .padding(.top, 6)
                .padding(.bottom, 8)
        }
        .animation(Motion.layout, value: choices.map(\.id))
    }

    /// The tag over the field: a chip per agent the message goes to.
    private var tagRow: some View {
        HStack(spacing: 6) {
            ForEach(shownTags, id: \.self) { id in
                HStack(spacing: 5) {
                    if let bot = model.bots[id] { CharacterAvatar(bot: bot, size: 16, animated: false) }
                    Text("@\(model.authorName(id))").kithText(.secondary).fontWeight(.semibold).foregroundStyle(Palette.ink)
                }
                .padding(.horizontal, 9).padding(.vertical, 4)
                .background(Palette.panel, in: Capsule())
            }
            Spacer(minLength: 0)
        }
        .padding(.leading, 14)
        .padding(.top, 8)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Sending to \(shownTags.map { model.authorName($0) }.joined(separator: " and "))")
    }

    private func pick(_ agent: String) {
        let result = RoomSend.pick(agent, tags: shownTags, swapped: swapped)
        tags = result.tags
        swapped = result.swapped
        if let at = draft.lastIndex(of: "@") { draft = String(draft[..<at]) }
        focused = true
    }

    private func submit() {
        let plans = RoomSend.plans(text: draft, tags: shownTags, from: from)
        guard !plans.isEmpty else { return }
        let text = draft
        draft = ""
        Task {
            var failed = false
            for plan in plans {
                do { sent(try await model.sendFromRoom(plan)) } catch { failed = true; model.lastError = "Couldn't send: \(error.localizedDescription)" }
            }
            if failed, draft.isEmpty { draft = text }
        }
    }
}
