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
        RoomNames(agent: { model.authorName($0) }, prompters: model.promptNames, person: { model.postingPerson(of: $0) })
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
                    .id(topicId)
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
        var previous: RoomRow?
        for row in rows {
            let before = previous
            let mine = if case let .user(entry) = row { model.isOwnMessage(entry) } else { false }
            out.append(ConversationRow(row.id, isOwnMessage: mine) { rowView(row, after: before) })
            previous = row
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

    @ViewBuilder private func rowView(_ row: RoomRow, after previous: RoomRow?) -> some View {
        switch row {
        case .day(let date):
            TimeSeparator(date: date, dayOnly: true)
        case .prompt(_, let who, let text, _):
            PromptLine(who: who, text: text, lines: nil).padding(.top, 12)
        case .user(let entry):
            ChatRow(entry: entry, groupStart: RoomFlow.groupStart(entry, after: previous, invitee: model.myRooms[entry.botId] != nil, people: model.hasPeople(entry.botId)), chat: model.bots[entry.botId])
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
        .contextActions { MessageText.menu(line.text, [MenuItem("Copy", icon: "square.on.square") { Pasteboard.copy(line.text) }]) }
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
    @State private var message = RoomDraft()
    @State private var dictation = Dictation()
    @FocusState private var focused: Bool

    private var draft: String { message.text }
    private var sending: Bool { model.sendingTopics.contains(topicId) }
    private var defaultTag: String? { RoomSend.defaultTag(entries: entries, topicAgents: topicAgents) }
    private var shownTags: [String] { message.recipients(defaultTag: defaultTag) }
    private var from: HostContract.SendFrom? { RoomSend.root(in: entries) }
    private var canSend: Bool {
        !sending && model.connection == .online && !shownTags.isEmpty && from != nil && choices.isEmpty &&
        !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func restore() {
        let stored = model.composerDraft(for: "topic:" + topicId)
        message = (try? JSONDecoder().decode(RoomDraft.self, from: Data(stored.utf8))) ?? RoomDraft()
    }

    private func save() {
        guard let bytes = try? JSONEncoder().encode(message) else { return }
        model.setComposerDraft(message == RoomDraft() ? "" : String(decoding: bytes, as: UTF8.self), for: "topic:" + topicId)
    }

    private func edit(_ text: String) {
        message.edit(text, defaultTag: defaultTag)
        save()
    }

    private func toggleMic() {
        if dictation.listening {
            dictation.stop()
            focused = true
        } else {
            let before = draft
            Task { await dictation.start { said in edit(Dictation.join(before, said)) } }
        }
    }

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
        model.bots.values.filter { !$0.isGroup && $0.botGuest == nil && !$0.hidden && !$0.isFlagged }.sorted { $0.name < $1.name }.map(\.id)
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
        if sending { return "Sending…" }
        if shownTags.isEmpty { return "Choose an agent below" }
        return shownTags.count == 1 ? "Message " + model.authorName(shownTags[0]) + "…" : "Message selected agents…"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if !choices.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(choices, id: \.id) { choice in
                            Button { pick(choice.id, typed: true) } label: {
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
            ChatDock(text: Binding(get: { draft }, set: { edit($0) }), placeholder: placeholder, showsCall: false,
                     onSend: submit, onMic: toggleMic, micListening: dictation.listening, micWithText: true,
                     canSend: canSend, showsPlus: false, focus: $focused, tools: AnyView(recipientMenu)) {
                tagRow
            }
            .disabled(sending)
            .padding(.top, 6)
            .padding(.bottom, 8)
        }
        .onAppear { restore() }
        .onChange(of: sending) { if !sending { restore() } }
        .onDisappear { dictation.stop() }
        .animation(Motion.layout, value: choices.map(\.id))
    }

    private var recipientMenu: some View {
        Menu {
            ForEach(RoomSend.choices(inRoom: inRoom, all: everyone), id: \.id) { choice in
                Button {
                    pick(choice.id, adding: true)
                } label: {
                    if shownTags.contains(choice.id) {
                        Label(model.authorName(choice.id), systemImage: "checkmark")
                    } else {
                        Text(model.authorName(choice.id))
                    }
                }
                .disabled(shownTags == [choice.id])
            }
        } label: {
            Label("Recipients", systemImage: "at")
                .font(.subheadline.weight(.medium))
                .lineLimit(1).frame(minHeight: 44).padding(.horizontal, 10)
        }
        .foregroundStyle(Palette.ink)
    }

    private var tagRow: some View {
        VStack(alignment: .leading, spacing: 4) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(shownTags, id: \.self) { id in
                        tagButton(id)
                    }
                }.padding(.horizontal, 12)
            }
            if model.connection != .online || from == nil || shownTags.count > 1 || !message.nonces.isEmpty {
                Text(statusLine).font(.footnote).foregroundStyle(Palette.muted).padding(.horizontal, 16)
            }
        }.padding(.top, 6)
    }

    @ViewBuilder private func tagButton(_ id: String) -> some View {
        if shownTags.count > 1 {
            Button { pick(id, adding: true) } label: { tagLabel(id, removing: true) }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("Remove " + model.authorName(id)))
        } else {
            Menu { alternatives(to: id) } label: { tagLabel(id, removing: false) }
                .accessibilityLabel(Text("Change recipient, " + model.authorName(id)))
        }
    }

    private func alternatives(to current: String) -> some View {
        let ids = RoomSend.choices(inRoom: inRoom, all: everyone).map(\.id)
        return ForEach(ids, id: \.self) { id in
            Button(model.authorName(id)) {
                message.replace(with: id)
                save()
                focused = true
            }
            .disabled(current == id)
        }
    }

    private func tagLabel(_ id: String, removing: Bool) -> some View {
        HStack(spacing: 5) {
            if let bot = model.bots[id] { CharacterAvatar(bot: bot, size: 20, animated: false) }
            Text("@" + model.authorName(id)).font(.subheadline.weight(.medium))
            Image(systemName: removing ? "xmark" : "chevron.down").font(.caption2)
        }
        .foregroundStyle(Palette.ink)
        .padding(.horizontal, 10).padding(.vertical, 6)
        .background(Palette.panel, in: Capsule())
        .frame(minHeight: 44).contentShape(Rectangle())
    }

    private var statusLine: String {
        if sending { return "Sending…" }
        if model.connection != .online { return "Reconnect to send. Your draft is saved." }
        if from == nil { return "Waiting for a conversation in this room." }
        if !message.nonces.isEmpty { return "Only unsent recipients are selected. Send again to retry." }
        return "Sends separately to \(shownTags.count) agents."
    }

    private func pick(_ agent: String, typed: Bool = false, adding: Bool = false) {
        guard !sending else { return }
        message.pick(agent, defaultTag: defaultTag, adding: adding)
        if typed, let at = draft.lastIndex(of: "@") { edit(String(draft[..<at])) }
        save()
        focused = true
    }

    private func submit() {
        guard canSend else { return }
        dictation.stop()
        let plans = RoomSend.plans(text: draft, tags: shownTags, from: from)
        guard !plans.isEmpty else { return }
        if message.tags.isEmpty, let id = shownTags.first { message.pick(id, defaultTag: defaultTag) }
        model.sendingTopics.insert(topicId)
        message.begin()
        save()
        Task {
            defer { model.sendingTopics.remove(topicId) }
            for plan in plans {
                guard let nonce = message.nonces[plan.botId] else { continue }
                do {
                    sent(try await model.sendFromRoom(plan, nonce: nonce))
                    message.delivered(plan.botId)
                    save()
                } catch {
                    model.lastError = "Couldn't send to \(model.authorName(plan.botId)). \(error.localizedDescription)"
                }
            }
        }
    }
}
