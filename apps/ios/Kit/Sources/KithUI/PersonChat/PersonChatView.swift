import KithKit
import SwiftUI

/// A chat with one person, for the side that owns agents and for the side that doesn't (spec §3). The header opens the
/// person page (or the contact sheet); the footer is the composer while the contact is live and a bar once it is over.
public struct PersonChatView: View {
    let store: PersonChatStore
    let contactId: String
    /// Tap on the face or name: the agent owner's person page, the other side's contact sheet.
    let openPage: () -> Void
    let back: () -> Void
    /// The header's second line while the contact is live ("Uses architect, coder"); nil shows none.
    var subline: String?
    var focusComposer = false
    /// The owner's way to let the person use an agent on her own; nil for the side that owns no agents.
    var agentAccess: PersonChatAgentAccess?
    /// The non-owning side's Open on a share card; nil where nothing can be opened (previews).
    var shareOpening: ShareOpening?
    @FocusState private var focused: Bool
    @State private var draft = ""
    @State private var failed: PersonChatItem?
    @State private var confirmUndo = false
    @State private var confirmDelete = false
    @State private var agentSheet: AgentTarget?
    @State private var showShare = false
    /// A tapped quote: the message the chat scrolls to and washes once (the look of `UIView.flash()`).
    @State private var jumpTo: String?
    @State private var flashing: String?
    @State private var flashOn = false
    @Environment(\.colorScheme) private var colorScheme
    @Environment(AccountStore.self) private var accounts: AccountStore?

    /// An agent whose face or name was tapped.
    private struct AgentTarget: Identifiable {
        var agent: String
        var name: String
        /// One of this account's own agents, not the other person's shared one.
        var mine: Bool
        var id: String { agent }
    }

    public init(store: PersonChatStore, contactId: String, subline: String? = nil, focusComposer: Bool = false,
                agentAccess: PersonChatAgentAccess? = nil, shareOpening: ShareOpening? = nil,
                openPage: @escaping () -> Void, back: @escaping () -> Void) {
        self.store = store
        self.contactId = contactId
        self.subline = subline
        self.focusComposer = focusComposer
        self.agentAccess = agentAccess
        self.shareOpening = shareOpening
        self.openPage = openPage
        self.back = back
    }

    private var contact: Contact? { store.contact(contactId) }
    private var faceSeed: String { accounts?.drawnSeed(userId: contact?.other.userId, else: contactId) ?? contact?.other.userId ?? contactId }
    private var name: String { contact.map(PersonChatNames.display) ?? "" }
    private var items: [PersonChatItem] { store.items(contactId) }
    /// This account owns agents to share and @: the gate for every share entry, whoever added whom.
    private var iOwnAgents: Bool { store.ownsAgents }
    /// The message the box replies to, while it is still in the chat.
    private var replying: PersonChatItem? { store.replyTo[contactId].flatMap { id in items.first { $0.id == id } } }
    private var canReply: Bool { contact.map { PersonChatFooter.of($0) == .composer } == true }
    /// Who wrote a message, for the quote card: "You" for the phone's own words.
    private func quoteName(_ item: PersonChatItem) -> String { item.author?.name ?? (item.kind == .mine ? "You" : name) }
    /// Labels over bubbles only matter once an agent has spoken: a plain chat of two reads as it always did.
    private var hasAgents: Bool { items.contains { $0.author != nil || $0.join != nil } }

    public var body: some View {
        VStack(spacing: 0) {
            header
            thread
            footer
        }
        .background(Palette.background)
        .hidesSystemNavigationBar()
        .task {
            draft = store.draft(contactId)
            store.markRead(contactId)
            if focusComposer { focused = true }
        }
        .task(id: store.ownsAgents) { if store.ownsAgents { await store.loadAgents(contactId) } }
        .onChange(of: items.count) { _, _ in store.markRead(contactId) }
        .onChange(of: draft) { _, text in store.setDraft(text, for: contactId) }
        .confirmationDialog("", isPresented: Binding(get: { failed != nil }, set: { if !$0 { failed = nil } }), titleVisibility: .hidden) {
            if let item = failed {
                if item.delivery == .failed {
                    Button("Try Again") { Task { await store.retry(item.id, in: contactId) } }
                }
                Button("Delete", role: .destructive) { store.delete(item.id, in: contactId) }
            }
        }
        .kithSheet(item: $agentSheet) { target in agentSheetView(target) }
        .kithSheet(isPresented: $showShare) {
            ShareWithPersonSheet(store: store, contactId: contactId, agents: store.shareable, host: nil)
        }
        .kithDialog("\(PersonChatWords.addBack(name))?", isPresented: $confirmUndo, message: PersonChatWords.addBackMessage(name)) {
            [DialogAction("Add Back") { Task { _ = await store.undo(contactId) } }]
        }
        .kithDialog("Delete this chat?", isPresented: $confirmDelete,
                    message: "It's removed from this \(Self.deviceWord)."
                        + (contact?.endedBy == .system ? "" : " \(PersonChatWords.copyStays(name))")) {
            [DialogAction("Delete", destructive: true) { store.deleteChat(contactId); back() }]
        }
    }

    private static var deviceWord: String {
        #if canImport(UIKit)
        UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
        #else
        "device"
        #endif
    }

    // MARK: header

    private var header: some View {
        ScreenHeader {
            BackButton(action: back)
        } title: {
            Button(action: openPage) {
                HStack(spacing: 8) {
                    PersonFace(name: name, id: faceSeed, size: 30, faded: contact?.live == false)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(name).kithText(.topBar).fontWeight(.semibold).foregroundStyle(Palette.ink).lineLimit(1)
                        if let line = headerLine {
                            Text(line).kithText(.secondary).foregroundStyle(Palette.muted).lineLimit(1)
                        }
                    }
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("\(name), open page"))
        } trailing: {
            Color.clear.frame(width: 44, height: 44)
        }
    }

    /// The side that owns no agents has no second line; the owner's names what is shared, or says Removed.
    private var headerLine: String? {
        guard let contact else { return nil }
        // A deleted account was not removed by anyone, and the title already says it.
        if !contact.live { return contact.endedBy == .system ? nil : "Removed" }
        if contact.paused == true { return "Paused · can still message you" }
        return subline
    }

    // MARK: thread

    private var thread: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(spacing: 0) {
                    if items.isEmpty {
                        empty
                    }
                    ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                        let previous = index > 0 ? items[index - 1] : nil
                        let next = index + 1 < items.count ? items[index + 1] : nil
                        if previous == nil || PersonChatTime.dayLabel(for: previous?.at ?? 0) != PersonChatTime.dayLabel(for: item.at) {
                            Text(PersonChatTime.dayLabel(for: item.at)).kithText(.secondary).foregroundStyle(Palette.muted)
                                .padding(.vertical, 10)
                        }
                        row(item, previous: previous, next: next)
                            .background(alignment: .center) {
                                RoundedRectangle(cornerRadius: 12, style: .continuous).fill(flashColor).padding(.horizontal, -8)
                                    .opacity(flashing == item.id && flashOn ? 1 : 0)
                            }
                            .id(item.id)
                    }
                    ForEach(store.outbox(contactId)) { row in
                        ShareOutboxCardView(row: row, sending: store.isSendingShare(row.requestId), name: name, addBack: {
                            Task { _ = await store.addBack([], with: contactId) }
                        }).padding(.top, 10).id(row.id)
                    }
                    Color.clear.frame(height: 8).id("end")
                }
                .padding(.horizontal, KithSpacing.gutter)
            }
            .defaultScrollAnchor(.bottom)
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: items.last?.id) { _, _ in withAnimation { proxy.scrollTo("end", anchor: .bottom) } }
            .task {
                // The message a Work row opened this chat on, when it is loaded; any other id leaves the chat at the bottom.
                guard let id = store.focus else { return }
                store.focus = nil
                if items.contains(where: { $0.id == id }) { proxy.scrollTo(id, anchor: .center) }
            }
            .onChange(of: store.outbox(contactId).count) { _, _ in withAnimation { proxy.scrollTo("end", anchor: .bottom) } }
            .onChange(of: jumpTo) { _, id in
                guard let id else { return }
                jumpTo = nil
                withAnimation { proxy.scrollTo(id, anchor: .center) }
                Task { await flash(id) }
            }
        }
    }

    /// Ink at 8% in light, white at 14% in dark; never the tint (the same wash as a jump in a bot chat).
    private var flashColor: Color { colorScheme == .dark ? .white.opacity(0.14) : Palette.ink.opacity(0.08) }

    /// Shows at once, holds 0.3 s, fades over 1.4 s.
    private func flash(_ id: String) async {
        flashing = id
        flashOn = true
        try? await Task.sleep(for: .seconds(0.3))
        withAnimation(.easeOut(duration: 1.4)) { flashOn = false }
        try? await Task.sleep(for: .seconds(1.4))
        if flashing == id, !flashOn { flashing = nil }
    }

    /// The message a quote came from: the newest earlier one that quotes as the same line.
    private func original(of item: PersonChatItem, quote: String) -> String? {
        let end = items.firstIndex { $0.id == item.id } ?? items.endIndex
        let want = quote.hasSuffix("…") ? String(quote.dropLast()) : quote
        return items[..<end].last { other in
            guard other.kind == .mine || other.kind == .theirs, let line = ReplyQuote.line(ofText: other.text) else { return false }
            return (line.hasSuffix("…") ? String(line.dropLast()) : line) == want
        }?.id
    }

    private var empty: some View {
        VStack(spacing: 8) {
            PersonFace(name: name, id: faceSeed, size: 64)
            Text(PersonChatWords.notTalked(name)).kithText(.body).fontWeight(.semibold).foregroundStyle(Palette.ink)
                .multilineTextAlignment(.center)
            Text("Messages here are encrypted end to end. The cloud passes them on but can't read them.") // pronoun-ok: about bots, agents or things
                .kithText(.secondary).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
        }
        .padding(.top, 60).padding(.horizontal, 24)
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder private func row(_ item: PersonChatItem, previous: PersonChatItem?, next: PersonChatItem?) -> some View {
        let sameRunAsPrevious = previous.map { runKey($0) == runKey(item) && item.at - $0.at < 120_000 } ?? false
        let endsRun = !(next.map { runKey($0) == runKey(item) && $0.at - item.at < 120_000 } ?? false)
        switch item.kind {
        case .mine, .theirs:
            bubble(item, startsRun: !sameRunAsPrevious, endsRun: endsRun).padding(.top, previous == nil ? 0 : sameRunAsPrevious ? 2 : 10)
        case .agentJoined:
            joinLine(item)
        case .unreadable:
            systemLine("A message couldn't be read")
        case .addedByMe:
            systemLine(PersonChatWords.youAdded(name, when: Date.now.timeIntervalSince1970 * 1000 - Double(item.at) < 3_600_000 ? "now" : PersonChatTime.dayLabel(for: item.at)))
        case .shareCard:
            if let card = item.share {
                ShareCardView(card: card, ownerName: name, otherName: name, at: item.at, note: shareOpening?.note(card.card)) { agent in
                    shareOpening?.open(card, agent)
                }
                .padding(.top, 10)
            }
        case .contactAdded: systemLine(PersonChatWords.addedYou(name, via: item.text))
        case .removedByMe: systemLine(PersonChatWords.youRemoved(name))
        case .removedByThem: systemLine(contact?.endedBy == .system ? PersonChatNames.deletedLine : PersonChatWords.removedYou(name))
        case .addedBackByMe: systemLine(PersonChatWords.youAddedBack(name))
        case .addedBackByThem: systemLine(PersonChatWords.addedYouBack(name))
        case .newDevice:
            Button(action: openPage) {
                systemLine(PersonChatWords.newDevice(name, computer: item.computer, platform: item.text))
            }
            .buttonStyle(.plain)
        }
    }

    /// A run is one speaker's bubbles: the sender, or one of the owner's agents.
    private func runKey(_ item: PersonChatItem) -> String { "\(item.kind.rawValue)/\(item.author?.agent ?? "")" }

    private func open(_ agent: String, _ name: String, mine: Bool) { agentSheet = AgentTarget(agent: agent, name: name, mine: mine) }

    /// "You brought in architect" with the level, for the owner; "Kai's architect joined for this question" for the side that owns no agents.
    @ViewBuilder private func joinLine(_ item: PersonChatItem) -> some View {
        if let join = item.join {
            if join.byMe ?? iOwnAgents {
                HStack(spacing: 8) {
                    Text("You brought in \(join.name)").kithText(.secondary).foregroundStyle(Palette.muted)
                    levelButton(join)
                }
                .frame(maxWidth: .infinity).padding(.horizontal, 24).padding(.vertical, 12)
            } else {
                Button { open(join.agent, join.name, mine: false) } label: {
                    systemLine(PersonChatWords.joined(name, agent: join.name))
                }
                .buttonStyle(.plain)
            }
        }
    }

    /// The small button after a join line: the level now, opening the agent's sheet while the chat takes agents.
    @ViewBuilder private func levelButton(_ join: PersonChatItem.Join) -> some View {
        let level = store.level(of: join.agent, in: contactId) ?? (store.agents[contactId] == nil ? PersonChatLevel(join.level) : nil)
        let label = HStack(spacing: 3) {
            Text(level?.title ?? "Removed").kithText(.secondary).fontWeight(.semibold)
            if store.takesAgents(contactId) { Image(systemName: "chevron.down").font(.system(size: 9, weight: .bold)) }
        }
        .foregroundStyle(level == nil ? Palette.muted : Palette.ink2)
        .padding(.horizontal, 8).frame(minHeight: 26)
        .background(Palette.panel, in: Capsule())
        if store.takesAgents(contactId) {
            Button { open(join.agent, join.name, mine: true) } label: { label }.buttonStyle(.plain)
                .accessibilityLabel(Text("\(join.name), \(level?.title ?? "removed"). Open"))
        } else {
            label
        }
    }

    @ViewBuilder private func agentSheetView(_ target: AgentTarget) -> some View {
        if target.mine {
            PersonChatAgentSheet(agent: target.agent, agentName: target.name, contactName: name,
                                 level: store.level(of: target.agent, in: contactId), shared: agentAccess?.shared(target.agent),
                                 setLevel: { level in Task { await store.setLevel(level, of: target.agent, in: contactId) } },
                                 share: { Task { _ = await agentAccess?.share(target.agent, store.level(of: target.agent, in: contactId) == .work ? .work : .chat) } },
                                 remove: { Task { await store.removeAgent(target.agent, from: contactId) } })
        } else {
            KaiAgentSheet.personChat(agent: target.agent, agentName: target.name, ownerName: name) {
                draft = "Could you share \(target.name) with me?"
                focused = true
            }
        }
    }

    private func systemLine(_ text: String) -> some View {
        Text(text).kithText(.secondary).foregroundStyle(Palette.muted).multilineTextAlignment(.center)
            .frame(maxWidth: .infinity).padding(.horizontal, 24).padding(.vertical, 12)
    }

    private func bubble(_ item: PersonChatItem, startsRun: Bool, endsRun: Bool) -> some View {
        let agent = item.author
        let mine = item.kind == .mine && agent == nil
        let caption = PersonChatCaption.of(item, in: items)
        let broken = caption == .notSentRetry || caption == .notSentRemoved
        return VStack(alignment: mine ? .trailing : .leading, spacing: 3) {
            if startsRun, !mine, hasAgents {
                // "architect · Kai's" for the side that owns no agents, the agent's name for the owner, "Kai" over the owner's own words.
                if let agent {
                    Button { open(agent.agent, agent.name, mine: item.kind == .mine) } label: {
                        Text(item.kind == .mine ? agent.name : "\(agent.name) · \(OwnAccountWords.possessive(PersonName.mention(name)))").kithText(.secondary).foregroundStyle(Palette.muted)
                    }
                    .buttonStyle(.plain)
                    .padding(.leading, 34)
                } else {
                    Text(name).kithText(.secondary).foregroundStyle(Palette.muted).padding(.leading, 34)
                }
            }
            HStack(alignment: .bottom, spacing: 6) {
                if mine {
                    Spacer(minLength: 48)
                    if broken { Image(systemName: "exclamationmark.circle.fill").font(.system(size: 20)).foregroundStyle(Palette.danger) }
                } else {
                    // Their face at the bottom of each run of their bubbles; yours never shows.
                    if endsRun {
                        if let agent {
                            Button { open(agent.agent, agent.name, mine: item.kind == .mine) } label: { PersonChatAgentFace(agent: agent.agent, name: agent.name, size: 28) }
                                .buttonStyle(.plain)
                                .accessibilityLabel(Text(agent.name))
                        } else {
                            PersonFace(name: name, id: faceSeed, size: 28)
                        }
                    } else {
                        Color.clear.frame(width: 28, height: 28)
                    }
                }
                let parts = ReplyQuote.split(item.text)
                VStack(alignment: .leading, spacing: 6) {
                    if let quote = parts.quote {
                        let origin = original(of: item, quote: quote)
                        ReplyQuoteBlock(quote: quote, jump: origin.map { id in { jumpTo = id } })
                    }
                    Text(parts.body).kithText(.body).foregroundStyle(Palette.ink)
                }
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .background(mine ? Palette.bubbleUser : Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                    .opacity(item.delivery == .sending || item.delivery == .waiting ? 0.55 : 1)
                    .contextMenu {
                        Section("\(mine ? "Sent" : "Received") \(PersonChatTime.dayLabel(for: item.at)) · \(PersonChatTime.rowLabel(for: item.at))") {
                            if canReply, ReplyQuote.line(ofText: item.text) != nil {
                                Button("Reply", systemImage: "arrowshape.turn.up.left") {
                                    store.replyTo[contactId] = item.id
                                    focused = true
                                }
                            }
                            Button("Copy", systemImage: "square.on.square") { Pasteboard.copy(parts.body) }
                        }
                    }
                    .onTapGesture { if broken { failed = item } }
                    .accessibilityHint(broken ? "Not sent. Double tap to try again." : "")
                if !mine { Spacer(minLength: 48) }
            }
            if let caption {
                captionText(caption).onTapGesture { if broken { failed = item } }
            }
        }
        .frame(maxWidth: .infinity, alignment: mine ? .trailing : .leading)
    }

    @ViewBuilder private func captionText(_ caption: PersonChatCaption) -> some View {
        switch caption {
        case .sending: Text("Sending…").kithText(.secondary).foregroundStyle(Palette.muted)
        case .waiting: Text("Waiting for a connection").kithText(.secondary).foregroundStyle(Palette.muted)
        case .sent: Text("Sent").kithText(.secondary).foregroundStyle(Palette.muted)
        case .notSentRetry: Text("Not sent · Retry").kithText(.secondary).foregroundStyle(Palette.danger)
        case .notSentRemoved:
            Text("Not sent · " + (contact?.endedBy == .me ? PersonChatWords.wasRemoved(name)
                                 : contact?.endedBy == .system ? PersonChatNames.deletedLine : PersonChatWords.removedYou(name)))
                .kithText(.secondary).foregroundStyle(Palette.danger)
        }
    }

    // MARK: footer

    /// Above the box until the first share goes out: the one next thing to do with someone just added.
    private var shareChip: some View {
        HStack {
            Button { showShare = true } label: {
                Text(PersonChatWords.shareAgent(name)).kithText(.secondary).fontWeight(.semibold).foregroundStyle(Palette.ink)
                    .padding(.horizontal, 14).frame(height: 34)
                    .background(Palette.background, in: Capsule())
                    .overlay(Capsule().strokeBorder(Palette.border, lineWidth: 1))
            }
            .buttonStyle(.plain)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, KithSpacing.gutter)
    }

    @ViewBuilder private var footer: some View {
        if let contact {
            switch PersonChatFooter.of(contact) {
            case .composer:
                if iOwnAgents, !store.hasShared(contactId) {
                    shareChip
                }
                PersonChatComposer(text: $draft, placeholder: PersonChatWords.message(name), focus: $focused,
                                   agents: store.mentionable,
                                   shareTitle: iOwnAgents ? PersonChatWords.shareAgent(name) : nil, onShare: { showShare = true },
                                   quote: replying.flatMap { item in
                                       ReplyQuote.line(ofText: item.text).map { line in
                                           PersonChatComposer.Quote(name: quoteName(item), line: line, mine: item.kind == .mine && item.author == nil) {
                                               withAnimation(Motion.layout) { store.replyTo[contactId] = nil }
                                           }
                                       }
                                   }) {
                    let text = ReplyQuote.compose(quote: replying.flatMap { ReplyQuote.line(ofText: $0.text) }, text: draft)
                    store.replyTo[contactId] = nil
                    draft = ""
                    Task { await store.send(text, to: contactId) }
                }
                .padding(.vertical, 6)
            case .undoBar:
                PersonChatEndedBar(text: PersonChatWords.cantMessageYou(name), button: "Undo") { confirmUndo = true }
            case .readOnlyBar:
                PersonChatEndedBar(text: "You can still read this chat, but you can't reply.", button: "Delete") { confirmDelete = true }
            case .unavailable:
                EmptyView()
            }
            if let error = store.error {
                Text(error).font(.footnote).foregroundStyle(Palette.danger).padding(.horizontal, KithSpacing.gutter).padding(.bottom, 6)
            }
        }
    }
}

/// How the owner lets the other person use an agent on her own (`setPersonAccess`, which the screen reaches).
public struct PersonChatAgentAccess {
    /// What she has of the agent already, if anything.
    public var shared: (String) -> ShareLevel?
    public var share: (String, ShareLevel) async -> Bool

    public init(shared: @escaping (String) -> ShareLevel?, share: @escaping (String, ShareLevel) async -> Bool) {
        self.shared = shared
        self.share = share
    }
}
