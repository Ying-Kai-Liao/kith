import KithKit
import SwiftUI

/// The rows a conversation is made of.

/// Which reply's context line is open: a tap opens that one (closing any other) or closes it if open.
enum ContextLineToggle {
    static func tapped(_ id: String, open: String?) -> String? { open == id ? nil : id }
}

/// One chat-visible entry in a chat or a thread, with what can be done to it.
struct ChatRow: View {
    let entry: Entry
    let groupStart: Bool
    /// The bot or group the chat belongs to.
    let chat: Bot?
    /// Reply to this message (a quote over the composer); nil where nothing is sent (read-only chats).
    var onReply: ((Entry) -> Void)?
    /// "Make a topic from here" on this message; nil unless the owner may (see `ThreadView.canMakeTopic`).
    var onMakeTopic: ((Entry) -> Void)?
    /// The thread this entry belongs to, when it is not its own: where an old entry's schedule is read from.
    var promptThread: ThreadSummary?
    @Environment(BotStore.self) private var model
    @Environment(\.openAsk) private var openAsk
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// A Result card folded back to the reply ("Show as text"), for this row.
    @State private var resultAsText = false
    /// A tapped agent reply shows its time and context line under it. The chat holds which one is open
    /// (one at a time, closed by scrolling), so the row only gets whether it is this one.
    var showsContext = false
    var toggleContext: () -> Void = {}
    /// A late reply: the message it answers, when that is known.
    var lateQuote: ReplyOrigin?
    /// A reply of one's own: where its quote came from (see `BotStore.replyOrigin`).
    var quoteOrigin: ReplyOrigin?
    /// The chat folds long replies to their gist; `gistOpened` is this reply opened on its own, `toggleGist` flips that.
    var gistMode = false
    var gistOpened = false
    var toggleGist: () -> Void = {}
    /// The group thread of a group with people: a card sits in its agent's column.
    var cardColumn = false

    /// A card where the chat puts it: in the column beside its agent's face, or (elsewhere) as it is, full width.
    @ViewBuilder private func card(top: CGFloat, @ViewBuilder _ content: () -> some View) -> some View {
        if cardColumn, let card = ThreadFeed.groupCard(entry) {
            GroupAgentRow(entry: entry, agentId: card.agent, groupStart: groupStart && card.agent != nil) { content() }
                .padding(.top, groupStart ? 16 : card.agent == nil ? top : 4)
        } else {
            content().padding(.top, top)
        }
    }

    /// An agent's reply and what hangs under it, without the name above. `column` is the group-with-people layout.
    @ViewBuilder private func agentMessage(reply: (() -> Void)?, topicAction: (() -> Void)?, column: Bool) -> some View {
        FollowUpReplyLine(entry: entry)
        if let card = entry.data.richCard, card.drawsInChat, !(card.type == "result" && resultAsText) {
            if card.type == "news" {
                NewsCard(entry: entry, card: card)
            } else if card.type == "result", let model = ResultCardModel(card: card) {
                ResultCard(model: model) { withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { resultAsText = true } }
            } else {
                ScheduleCard(entry: entry, card: card)
            }
        } else {
            AgentBubble(entry: entry, reply: reply, makeTopic: topicAction, late: entry.data.isLate, lateQuote: lateQuote,
                        fold: ReplyFold.reason(for: entry, gistMode: gistMode), opened: gistOpened, toggleFold: toggleGist, trailing: column ? 24 : 40) {
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { toggleContext() }
            }
            if resultAsText, entry.data.richCard?.type == "result" {
                Button { withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { resultAsText = false } } label: {
                    Text("Shown as text · Show as card").font(.caption).foregroundStyle(Palette.muted)
                }
                .buttonStyle(.plain)
            }
        }
        Group {
            if entry.data.isLate { LateReasonLine(reason: entry.data.lateReason) }
            RoutineNameLine(entry: entry)
            AnsweredByLabel(answeredBy: entry.data.answeredBy)
            if showsContext, entry.data.status != "streaming" {
                ContextLineView(time: Self.clock(entry.date), percent: entry.data.contextPercent)
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .padding(.trailing, column ? 24 : 40)
                    .transition(.opacity)
            }
            ReactionsRow(entry: entry)
            FollowUpChips(entry: entry)
            if entry.data.hiddenFrom?.isEmpty == false { HiddenMarker(entry: entry) }
        }
        .padding(.leading, chat?.isGroup == true && !column ? 34 : 0)
    }

    var body: some View {
        let reply = onReply.map { reply in { reply(entry) } }
        let topicAction = onMakeTopic.map { make in { make(entry) } }
        // The replying agent's colour pair (in a group, the one who wrote it).
        let tint = AgentTint.resolve((entry.data.author.flatMap { model.bots[$0] } ?? chat)?.avatarColor)
        switch entry.kind {
        case "user" where RoomUnsend.isUnsent(entry):
            // A taken-back message is the same line for everyone, whoever wrote it.
            UnsentLine().padding(.top, groupStart ? 12 : 4)
        case "user" where BotGuestSender.label(entry, inBotGuestChat: chat?.botGuest != nil) != nil:
            // The outside bot talking: the other party, so leading with its own avatar, not Kai's bubble.
            VStack(alignment: .leading, spacing: 4) {
                BotSenderBubble(entry: entry, name: BotGuestSender.label(entry, inBotGuestChat: true) ?? "", provider: chat?.botGuest?.provider ?? "")
                HeldSendLine(entry: entry, marked: true, alignment: .leading)
            }
                .padding(.top, groupStart ? 12 : 4)
        case "user" where chat?.isGroup == true && entry.isRoomBotPost:
            // An outside bot someone brought into the room: its own face, name in Inter and the Bot tag.
            RoomBotRow(entry: entry, groupStart: groupStart, lateQuote: lateQuote)
                .padding(.top, groupStart || entry.data.isLate ? 12 : 4)
        case "user" where model.postingPerson(of: entry) != nil:
            // Another person in the room: a message like anyone's, not a line about one.
            if let person = model.postingPerson(of: entry) {
                PersonMessageRow(entry: entry, person: person, groupStart: groupStart, reply: reply, makeTopic: topicAction, origin: quoteOrigin)
                    .padding(.top, groupStart ? 16 : 4)
            }
        case "user" where entry.promptSource(thread: promptThread) == .others:
            // Someone or something else asked: not the owner's bubble. Who started it leads the line.
            VStack(alignment: .leading, spacing: 4) {
                PromptLine(who: model.promptNames.label(entry.resolvedPrompter(thread: promptThread)), text: entry.data.text ?? "", lines: nil)
                HeldSendLine(entry: entry, marked: true, alignment: .leading).padding(.horizontal, 12)
            }
                .padding(.top, groupStart ? 12 : 4)
        case "user":
            // Among other people, your own run says when it began, as theirs do.
            let among = chat?.isGroup == true && model.hasPeople(entry.botId)
            VStack(alignment: .trailing, spacing: 4) {
                if among, groupStart {
                    Text(entry.date, style: .time)
                        .font(KithFonts.inter(12, relativeTo: .caption)).foregroundStyle(Palette.muted)
                }
                // The fold counts what was typed, not the quote above it.
                UserBubble(entry: entry, botWorking: chat?.isWorking == true, reply: reply, makeTopic: topicAction, origin: quoteOrigin,
                           fold: gistMode ? OwnGist.folded(ReplyQuote.split(entry.data.text ?? "").body) : nil, opened: gistOpened, toggleFold: toggleGist)
                ReactionsRow(entry: entry)
                FollowUpChips(entry: entry)
                if entry.data.hiddenFrom?.isEmpty == false { HiddenMarker(entry: entry) }
            }
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.reactions)
            .padding(.top, groupStart ? (among ? 16 : 12) : 4)
        case "agent" where RoomInviteLogic.isOutcomeLine(entry):
            // The owner's answer to a proposal to let someone in, said by the host: a centred note, not a message.
            GroupNoteLine(lead: RoomInviteLogic.outcomeText(entry)).padding(.top, 8)
        case "agent" where entry.data.unanswered == true:
            UnansweredLine(entry: entry).padding(.top, 8)
        case "agent":
            // Among other people an agent sits in the same face column as they do.
            let among = chat?.isGroup == true && model.hasPeople(entry.botId)
            Group {
                if among {
                    GroupAgentRow(entry: entry, agentId: entry.data.author ?? chat?.id, groupStart: groupStart || entry.data.isLate) {
                        agentMessage(reply: reply, topicAction: topicAction, column: true)
                    }
                } else {
                    VStack(alignment: .leading, spacing: 4) {
                        if groupStart || entry.data.isLate {
                            // An invited person has no bots of the room's to read: her agents by name, the owner's as "coder · Kai's".
                            if model.myRooms[entry.botId] != nil {
                                MemberAgentLabel(room: entry.botId, agentId: entry.data.author ?? chat?.id)
                            } else {
                                AuthorLabel(botId: entry.data.author ?? chat?.id, late: entry.data.isLate)
                            }
                        }
                        agentMessage(reply: reply, topicAction: topicAction, column: false)
                    }
                }
            }
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: entry.data.reactions)
            .padding(.top, groupStart || entry.data.isLate ? (among ? 16 : 12) : 4)
        case "permission":
            card(top: 12) { VStack(alignment: .leading, spacing: 4) {
                // The proposal's card is the room's own (its author is the room), so it has no agent name over it.
                if chat?.isGroup == true, !cardColumn, !RoomInviteLogic.isCard(entry) { AuthorLabel(botId: entry.data.author) }
                if entry.data.room != nil, chat?.isGroup != true { CardOrigin(entry: entry) }
                if let fold = CardFold.of(entry) {
                    FoldedCard(fold: fold, pill: AskPill.of(entry), time: Self.clock(entry.date)) { permissionBody(tint: tint) }
                } else if let openAsk, asksInSheet, !entry.data.isConnectCard {
                    // A pending ask the person can answer is one slim line here; the card itself is in the sheet.
                    AskLine(entry: entry, tint: tint) { openAsk(entry.id) }
                } else {
                    permissionBody(tint: tint)
                }
            } }
        default:
            if let request = entry.data.connectionRequest {
                card(top: 12) { ConnectionRequestCard(entry: entry, request: request) }
            } else if let card = entry.data.handoff {
                self.card(top: 10) { HandoffCardRow(entry: entry, card: card) }
            } else if let card = entry.data.richCard, card.type == "plan", card.drawsInChat {
                // A run's plan is one card that changes in place; an older app shows the notice's text twin.
                self.card(top: 10) { PlanCard(entry: entry, card: card) }
            } else if let card = entry.data.richCard, card.type == "schedule", card.drawsInChat {
                // A routine's card arrives as a notice from the host, not as the bot's message.
                self.card(top: 10) { ScheduleCard(entry: entry, card: card) }
            } else if RoomPeopleLogic.isPersonNotice(entry) {
                PersonLine(entry: entry).padding(.top, 16)
            } else if !model.isOwner, model.myRooms[entry.botId] != nil, MemberGroupLogic.isPointer(entry) {
                if cardColumn, MemberGroupLogic.ask(from: entry) != nil, !RoomInviteLogic.isInvitePointer(entry) {
                    let agent = MemberGroupLogic.agent(named: entry.data.agent, in: model.groupAgents(entry.botId))?.id ?? entry.data.agent
                    GroupAgentRow(entry: entry, agentId: agent, groupStart: groupStart && agent != nil) { MemberPointerRow(entry: entry) }
                        .padding(.top, groupStart ? 16 : 4)
                } else {
                    MemberPointerRow(entry: entry).padding(.top, 8)
                }
            } else if model.isOwner, RoomInviteLogic.isInvitePointer(entry) {
                // No note while the card beside it waits (the card says it); never the host's own text as a notice.
                if let note = RoomInviteLogic.ownerNote(for: entry, entries: model.chat(entry.botId)) {
                    GroupNoteLine(lead: note.lead, emphasis: note.waiting).padding(.top, 8)
                }
            } else if model.isOwner, let note = MemberGroupLogic.ownerNote(for: entry, person: entry.data.waitingOn.flatMap { model.knownPersonName($0) }, agentName: entry.data.agent.flatMap { model.bots[$0]?.name }) {
                // A question that waits on a person in the room, or a hold that waits on the owner.
                GroupNoteLine(lead: note.lead, emphasis: note.waiting).padding(.top, 8)
            } else if model.isOwner, let agent = RoomPeopleLogic.waitingAgent(entry) {
                WaitingPointer(entry: entry, agent: agent).padding(.top, 8)
            } else {
                NoticeRow(entry: entry).padding(.top, 10)
            }
        }
    }

    private static func clock(_ date: Date) -> String {
        date.formatted(.dateTime.hour(.twoDigits(amPM: .omitted)).minute(.twoDigits))
    }

    /// The sheet answers this card: pending, this person's to answer, and not one a terminal or the owner holds. Those keep
    /// the whole card, with its "Open in the terminal" and "Only the computer's owner answers this." lines.
    private var asksInSheet: Bool {
        AskQueue.qualifies(entry, isOwner: model.isOwner) && !heldElsewhere && !RoomInviteLogic.isCard(entry)
            && chat?.botGuest.map({ $0.canAnswer(isOwner: model.isOwner) }) != false
    }

    /// The full approval, limit or key/access card.
    @ViewBuilder private func permissionBody(tint: AgentTint) -> some View {
        if entry.data.isConnectCard {
            ConnectCardView(entry: entry, agentName: connectAgent, answering: model.answering[entry.id], actions: model.connectActions(entry))
        } else if entry.data.isSecretCard {
            secretCard(tint: tint)
        } else if RoomInviteLogic.isCard(entry) {
            RoomInviteCardView(entry: entry, room: chat?.name, answering: model.answering[entry.id]) { model.respond(entry, option: $0) }
        } else if entry.data.limit != nil {
            // An agent at its monthly limit (the owner's message waits under it), or a person at theirs.
            LimitCardView(entry: entry, tint: tint, answering: model.answering[entry.id],
                          waiting: GuestPrompt.waitingText(for: entry, activity: chat?.activity, isOwner: model.isOwner),
                          time: Self.clock(entry.date), botChat: chat?.botGuest != nil,
                          respond: { option in model.respond(entry, option: option) })
        } else {
            PermissionCard(entry: entry, hostName: model.hostName, tint: tint, agent: chat, answering: model.answering[entry.id],
                           waiting: heldElsewhere ? "Open in the terminal: answer it there."
                           : chat?.botGuest.map({ !$0.canAnswer(isOwner: model.isOwner) }) == true ? "Only the computer's owner answers this."
                           : GuestPrompt.waitingText(for: entry, activity: chat?.activity, isOwner: model.isOwner),
                           respond: { option in model.respond(entry, option: option) },
                           held: heldModel, stop: { model.stopHolder(for: entry) }, stopped: model.stoppedRuns[entry.id])
        }
    }

    /// The chat's own agent: the card names it as the chat does.
    private var connectAgent: String { chat?.name ?? "The agent" }

    /// An Access or Key card. Old data (no `data.card`) never gets here.
    @ViewBuilder private func secretCard(tint: AgentTint) -> some View {
        let agent = entry.data.author.flatMap { model.bots[$0]?.name } ?? chat?.name ?? entry.data.agent ?? "The agent"
        if entry.data.card == "key" {
            KeyCard(entry: entry, agentName: agent, hostName: model.hostName, tint: tint, answering: model.answering[entry.id],
                    save: { account, values in try await model.provideSecret(entry, account: account, values: values) },
                    deny: { model.respond(entry, option: "deny") })
        } else {
            AccessCard(entry: entry, agentName: agent, tint: tint, answering: model.answering[entry.id]) { option in
                model.respond(entry, option: option)
            }
        }
    }

    /// The held row of an approved card whose session an old run still holds; Stop is the owner's.
    private var heldModel: HeldRunModel? {
        guard entry.data.status == "answered", let held = entry.data.held else { return nil }
        return HeldRunModel(held: held, mac: model.hostName, owner: model.isOwner, phase: model.holderPhases[held.session] ?? .idle)
    }

    /// The prompt is in a thread a terminal holds: read-only here.
    private var heldElsewhere: Bool {
        guard let root = entry.threadId else { return false }
        return model.allEntries(entry.botId).first { $0.id == root }?.data.thread?.isHeldElsewhere == true
    }
}

/// A chat's time separator: Today 3:27 AM.
struct TimeSeparator: View {
    let date: Date
    /// The divider holds a whole day (the room's), so it names the day and no time.
    var dayOnly = false

    var body: some View {
        Text(dayOnly ? RelativeTime.day(date) : RelativeTime.separator(date))
            .kithText(.secondary)
            .foregroundStyle(Palette.muted)
            .frame(maxWidth: .infinity)
            .padding(.top, 18)
            .padding(.bottom, 6)
    }
}

/// Who wrote a message in a group: their avatar and name in their color.
struct AuthorLabel: View {
    let botId: String?
    /// The reply came after its run was over: the Late tag follows the name.
    var late = false
    @Environment(BotStore.self) private var model

    var body: some View {
        let bot = botId.flatMap { model.bots[$0] }
        HStack(spacing: 8) {
            if let bot { CharacterAvatar(bot: bot, size: 24, animated: false).shadow(color: Palette.ink.opacity(0.12), radius: 4, y: 2) }
            Text(model.authorName(botId))
                .kithText(.agentName)
                .foregroundStyle(Palette.ink)
            if late { LateTag() }
        }
    }
}

struct UserBubble: View {
    let entry: Entry
    let botWorking: Bool
    var reply: (() -> Void)?
    var makeTopic: (() -> Void)?
    /// Where the quote above the words came from, when the message is a reply and the original is known.
    var origin: ReplyOrigin?
    /// Set while the chat is in Gist mode and the message is long (see `OwnGist`): the gist unless `opened`.
    var fold: (gist: String, lines: Int)?
    var opened = false
    var toggleFold: () -> Void = {}
    @State private var editingQueued = false
    @State private var replacement = ""
    @State private var selecting = false
    @Environment(BotStore.self) private var model

    private var inGroupRoom: Bool { model.myRooms[entry.botId] != nil || model.bots[entry.botId]?.isGroup == true }

    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            HStack(alignment: .bottom, spacing: 6) {
                if entry.data.send != nil { HeldSendMark() }
                VStack(alignment: .trailing, spacing: 4) {
                    if let attachments = entry.data.attachments, !attachments.isEmpty {
                        AttachmentList(attachments: attachments, botId: entry.botId)
                    }
                    if !(entry.data.text ?? "").isEmpty { text }
                }
            }
            status
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.leading, 56)
        .alert("Edit queued message", isPresented: $editingQueued) {
            TextField("Message", text: $replacement)
            Button("Cancel", role: .cancel) {}
            Button("Replace") { model.replaceQueued(entry, text: replacement) }
                .disabled(replacement.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || replacement == entry.data.text)
        } message: {
            Text("The edited message will go to the back of the queue.")
        }
    }

    private var text: some View {
        let parts = ReplyQuote.split(entry.data.text ?? "")
        return VStack(alignment: .leading, spacing: 6) {
            if let quote = parts.quote {
                let jump: (() -> Void)? = origin?.entry.map { id in { model.focusEntry = BotStore.FocusEntry(chat: entry.botId, entry: id) } }
                ReplyQuoteBlock(quote: quote, author: origin?.author, jump: jump)
            }
            VStack(alignment: .leading, spacing: 4) {
                if OwnGist.isTerminal(entry) {
                    Text(OwnGist.terminalTag).font(.caption2.italic()).foregroundStyle(Palette.muted)
                }
                if let fold, !opened {
                    Text(fold.gist).kithText(.body).foregroundStyle(Palette.ink).transition(.opacity)
                    GistToggle(title: OwnGist.moreTitle(lines: fold.lines), hint: "Shows the whole message", action: toggleFold)
                } else {
                    MentionText(text: parts.body, room: entry.botId).kithText(.body).foregroundStyle(Palette.ink).textSelection(.enabled).transition(.opacity)
                    if fold != nil { GistToggle(title: "less", hint: "Shows only the first sentence", action: toggleFold) }
                }
            }
        }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(Palette.bubbleUser, in: RoundedRectangle(cornerRadius: KithRadius.card + 4, style: .continuous))
                .contextActions(reactions: model.reactionPick(entry)) {
                    // Copy and Select Text leave the quote out: it is the other message's words.
                    var items = [
                        MenuItem("Copy", icon: "square.on.square") { Pasteboard.copy(parts.body) },
                        MenuItem("Select Text", icon: "selection.pin.in.out") { selecting = true },
                    ]
                    if let reply { items.insert(MenuItem("Reply", icon: "arrowshape.turn.up.left", action: reply), at: 0) }
                    if let makeTopic { items.append(MenuItem("Make a topic from here", detail: "This and the replies after it", icon: "rectangle.stack", divider: true, action: makeTopic)) }
                    // A group room has nothing queued: its own sent message is taken back inside the window, read when the
                    // menu opens. The host judges the window again and its refusal shows like any other.
                    if inGroupRoom ? RoomUnsend.canUnsend(entry, inGroupRoom: true) : entry.data.status == "queued" {
                        items.append(MenuItem("Unsend", icon: "arrow.uturn.backward", divider: true) { model.unsend(entry) })
                    }
                    return MessageText.menu(parts.body, items)
                }
                .kithSheet(isPresented: $selecting) { SelectTextSheet(text: parts.body) }
    }

    @ViewBuilder private var status: some View {
        switch entry.data.status {
        case "sending":
            Text("Sending…").font(.caption2).foregroundStyle(Palette.tertiary)
        case "queued":
            HStack(spacing: 10) {
                Text(UserStatusLine.queued(waitsFor: entry.data.waitsFor, botWorking: botWorking)).foregroundStyle(Palette.tertiary)
                if model.isOwner, entry.data.attachments?.isEmpty != false, entry.data.pasted?.isEmpty != false,
                   entry.data.waitsFor == nil, let text = entry.data.text, !text.isEmpty, !entry.isTask {
                    Button("Edit") {
                        replacement = text
                        editingQueued = true
                    }.frame(minHeight: 32)
                }
                if !inGroupRoom {
                    Button("Unsend", systemImage: "arrow.uturn.backward") { model.unsend(entry) }
                        .labelStyle(.iconOnly)
                        .help("Unsend")
                }
            }
            .buttonStyle(.plain)
            .font(.caption2)
        case "failed" where entry.data.send != nil:
            HeldSendLine(entry: entry)
        case "failed":
            HStack(spacing: 10) {
                Text("Failed to send").foregroundStyle(Palette.danger)
                Button("Resend", systemImage: "arrow.clockwise") { model.retry(entry) }.labelStyle(.iconOnly).help("Resend")
                Button("Delete", systemImage: "trash") { model.discard(entry) }.labelStyle(.iconOnly).help("Delete")
            }
            .buttonStyle(.plain)
            .font(.caption2.bold())
        case "cancelled":
            Text("Not sent").font(.caption2).foregroundStyle(Palette.tertiary)
        case "waiting":
            HStack(spacing: 10) {
                Text("Waiting for the computer to come online").foregroundStyle(Palette.tertiary)
                Button("Cancel", systemImage: "xmark.circle") { model.cancelQueued(entry) }
                    .labelStyle(.iconOnly)
                    .help("Don't send")
                    .accessibilityLabel("Don't send")
            }
            .buttonStyle(.plain)
            .font(.caption2)
        case "delivering":
            Text("Delivered to the computer").font(.caption2).foregroundStyle(Palette.tertiary)
        default:
                EmptyView()
        }
    }
}

struct AgentBubble: View {
    let entry: Entry
    var reply: (() -> Void)?
    var makeTopic: (() -> Void)?
    /// A late reply: outlined, with the line it answers when that is known.
    var late = false
    var lateQuote: ReplyOrigin?
    /// Set while the chat is in Gist mode and this reply is long: it shows only its first sentence unless `opened`.
    var fold: FoldReason?
    var opened = false
    var toggleFold: () -> Void = {}
    /// The room left clear on the right.
    var trailing: CGFloat = 40
    /// A tap on the bubble (links keep their own).
    var onTap: (() -> Void)?
    @State private var selecting = false
    @Environment(BotStore.self) private var model

    var body: some View {
        // Artifact links in the text stand in as cards under it; the text drops or retitles them.
        let page = (entry.data.files ?? []).isEmpty ? ArtifactLinks.process(entry.data.text ?? "", complete: entry.data.status != "streaming") : nil
        let text = page?.text ?? entry.data.text ?? ""
        VStack(alignment: .leading, spacing: 4) {
            Group {
                if let files = entry.data.files, !files.isEmpty {
                    let parts = ImageGridPlan.split(files)
                    if parts.images.count >= 2 {
                        ImageGrid(images: parts.images.map { file in
                            GalleryImage(id: file.id, name: file.name) { [model, entry] in
                                await model.fileDownloads.bytes(client: model.client, entry: entry, file: file)
                            }
                        }, fill: Palette.bubbleAgent)
                        ForEach(parts.others) { file in SharedFileView(entry: entry, file: file) }
                    } else {
                        ForEach(files) { file in SharedFileView(entry: entry, file: file) }
                    }
                } else if let page, page.text.isEmpty, !page.links.isEmpty {
                    EmptyView()
                } else if late {
                    LateBubble(quote: lateQuote, chat: entry.botId) {
                        MarkdownText(text, cached: entry.data.status != "streaming").equatable().fixedSize(horizontal: false, vertical: true)
                    }
                } else if case let .gist(gist)? = fold, !opened {
                    GistBubble(gist: gist, open: toggleFold)
                } else {
                    VStack(alignment: .leading, spacing: 6) {
                        MarkdownText(text, cached: entry.data.status != "streaming").equatable()
                            // A reply is never cut: take the height the text needs, whatever the row proposes.
                            .fixedSize(horizontal: false, vertical: true)
                        if fold != nil { GistToggle(title: "See less", hint: "Shows only the first sentence", action: toggleFold) }
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
                    .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: KithRadius.card + 4, style: .continuous))
                }
            }
                .onTapGesture { onTap?() }
                .contextActions(reactions: model.reactionPick(entry)) {
                    var items = [
                        MenuItem("Copy", icon: "square.on.square") { Pasteboard.copy(entry.data.text) },
                        MenuItem("Select Text", icon: "selection.pin.in.out") { selecting = true },
                    ]
                    if let reply { items.insert(MenuItem("Reply", icon: "arrowshape.turn.up.left", action: reply), at: 0) }
                    if let makeTopic { items.append(MenuItem("Make a topic from here", detail: "This and the replies after it", icon: "rectangle.stack", divider: true, action: makeTopic)) }
                    return MessageText.menu(entry.data.text ?? "", items)
                }
                .kithSheet(isPresented: $selecting) { SelectTextSheet(text: MarkdownText.plain(entry.data.text ?? "")) }
            if let links = page?.links, !links.isEmpty { ArtifactCards(links: links).padding(.top, 4) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, trailing)
    }
}


/// An outside bot's message in a group room. Late ones are outlined and say why; unprompted ones look like any other.
struct RoomBotRow: View {
    let entry: Entry
    let groupStart: Bool
    var lateQuote: ReplyOrigin?

    var body: some View {
        let late = entry.data.isLate
        VStack(alignment: .leading, spacing: 4) {
            if let sender = entry.data.roomBot, groupStart || late { RoomBotLabel(sender: sender, late: late) }
            if late {
                LateBubble(quote: lateQuote, chat: entry.botId) { text }
                    .contextActions { MessageText.linkItems(entry.data.text ?? "") }
                LateReasonLine(reason: entry.data.lateReason)
            } else {
                text
                    .padding(.horizontal, 14).padding(.vertical, 10)
                    .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: KithRadius.card + 4, style: .continuous))
                    .contextActions { MessageText.linkItems(entry.data.text ?? "") }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, 40)
    }

    private var text: some View {
        MentionText(text: entry.data.text ?? "", room: entry.botId, mentions: false).kithText(.body).foregroundStyle(Palette.ink).textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A message an outside bot wrote in a bot-guest chat: leading, with the bot's avatar and name. Read-only, so no reply menu.
struct BotSenderBubble: View {
    let entry: Entry
    let name: String
    let provider: String
    @Environment(BotStore.self) private var model

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            BotGuestAvatar(provider: provider, size: KithSize.botAvatarThread)
            VStack(alignment: .leading, spacing: 4) {
                Text(name).font(.subheadline.weight(.medium)).foregroundStyle(Palette.muted).lineLimit(1)
                MentionText(text: entry.data.text ?? "", room: entry.botId, mentions: false)
                    .kithText(.body)
                    .foregroundStyle(Palette.ink)
                    .textSelection(.enabled)
                    .padding(.horizontal, 14).padding(.vertical, 10)
                    .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: KithRadius.card + 4, style: .continuous))
                    .contextActions { MessageText.linkItems(entry.data.text ?? "") }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, 40)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text("\(name): \(entry.data.text ?? "")"))
        .accessibilityAddTraits(MessageLinks.find(entry.data.text ?? "").isEmpty ? [] : .isLink)
    }
}

struct NoticeRow: View {
    let entry: Entry
    @Environment(BotStore.self) private var model

    var body: some View {
        let text = entry.data.text ?? ""
        if entry.isRoomNotice {
            RoomNoticeLine(entry: entry)
        } else if let kind = ThreadFeed.writerDivider(entry, mac: model.hostName) {
            WriterDivider(kind, time: entry.date.formatted(date: .omitted, time: .shortened))
        } else if let line = VoiceCallLine.suffix(entry.data, at: entry.date) {
            Label("\(text)\(line)", systemImage: "waveform")
                .font(.footnote.monospacedDigit())
                .foregroundStyle(Palette.secondary)
                .frame(maxWidth: .infinity)
        } else {
            styled(text)
        }
    }

    @ViewBuilder private func styled(_ text: String) -> some View {
        switch entry.data.style {
        case "divider":
            HStack(spacing: 10) {
                Rectangle().fill(Palette.border).frame(height: 1)
                Text(text)
                    .font(.caption2)
                    .foregroundStyle(Palette.tertiary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 260)
                    .layoutPriority(1)
                Rectangle().fill(Palette.border).frame(height: 1)
            }
            .padding(.vertical, 6)
        case "error":
            Label {
                Text(text).font(.footnote).foregroundStyle(Palette.text).textSelection(.enabled)
            } icon: {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Palette.danger)
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.danger.opacity(0.12), in: RoundedRectangle(cornerRadius: 12))
        default:
            Text(text)
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
        }
    }
}

/// The bot's live activity line: a turning orb, what it's doing and for how long. Tapping it
/// unfolds what the bot is thinking right now.
struct WorkingIndicator: View {
    let bot: Bot
    /// The running turn's latest thinking, if the agent shares it.
    var thinking: String?
    /// In a group with people: "Working…" and the time, not the step. A wait still says what it waits for.
    var stepless = false
    @State private var expanded = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            Button {
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { expanded.toggle() }
            } label: {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        ThinkingOrb(state: bot.needsInput ? .listening : .working, size: 16, color: bot.needsInput ? Palette.warning : Palette.secondary)
                        Text(bot.activity.isEmpty || (stepless && !bot.needsInput) ? "Working…" : bot.activity)
                            .font(.subheadline)
                            .foregroundStyle(bot.needsInput ? Palette.warning : Palette.secondary)
                            .lineLimit(1)
                        if let started = bot.startedAt {
                            Text(Date(milliseconds: started), style: .timer)
                                .font(.footnote.monospacedDigit())
                                .foregroundStyle(Palette.tertiary)
                        }
                        if thinking != nil {
                            Image(systemName: "chevron.down")
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(Palette.tertiary)
                                .rotationEffect(.degrees(expanded ? 180 : 0))
                        }
                    }
                    if expanded, let thinking {
                        ScrollView {
                            Text(thinking)
                                .font(.footnote)
                                .foregroundStyle(Palette.secondary)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .defaultScrollAnchor(.bottom)
                        .frame(maxHeight: 180)
                        .fixedSize(horizontal: false, vertical: true)
                        .transition(.opacity)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            }
            .buttonStyle(.plain)
            .disabled(thinking == nil)
            .accessibilityHint(thinking == nil ? "" : expanded ? "Hides its thinking" : "Shows its thinking")
            Spacer(minLength: 40)
        }
    }
}

extension BotStore {
    /// The latest thinking of the turn running in a chat (`thread` nil) or thread: the newest
    /// thought since the last message.
    func currentThinking(_ botId: String, thread: String?) -> String? {
        for e in allEntries(botId).reversed() where e.threadId == thread {
            if e.kind == "user" || (e.kind == "agent" && e.data.final == true) { return nil }
            if e.kind == "thought", let text = e.data.text, !text.isEmpty { return text }
        }
        return nil
    }
}

extension BotStore {
    /// The quick-reaction row for a message.
    func reactionPick(_ entry: Entry) -> ReactionPick {
        ReactionPick(emoji: Self.quickReactions, chosen: entry.data.reactions ?? []) { self.react(entry, $0) }
    }
}

/// The user's reactions under a message: emoji are user content, so they stay emoji. Each is yours, so each has a
/// 1 pt ink outline; tapping one takes it back. The face button adds another.
struct ReactionsRow: View {
    let entry: Entry
    @Environment(BotStore.self) private var model

    var body: some View {
        if let reactions = entry.data.reactions, !reactions.isEmpty {
            HStack(spacing: 4) {
                ForEach(ReactionGroups.of(reactions), id: \.emoji) { group in
                    let emoji = group.emoji
                    Button { model.react(entry, emoji) } label: {
                        HStack(spacing: 4) {
                            Text(emoji).font(.system(size: 15))
                            Text("\(group.count)")
                                .font(.system(size: 13).monospacedDigit())
                                .foregroundStyle(Palette.ink)
                        }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(Palette.panel, in: Capsule())
                            .overlay(Capsule().strokeBorder(Palette.ink, lineWidth: 1))
                            .contentShape(Capsule())
                    }
                    .buttonStyle(PressScale())
                    .help("Remove \(emoji)")
                    .accessibilityLabel("\(emoji) \(group.count)")
                    .accessibilityHint("Removes your reaction")
                    .transition(.scale.combined(with: .opacity))
                }
                Menu {
                    ForEach(BotStore.quickReactions.filter { !reactions.contains($0) }, id: \.self) { emoji in
                        Button(emoji) { model.react(entry, emoji) }
                    }
                } label: {
                    Image(systemName: "face.smiling")
                        .font(.system(size: 14))
                        .foregroundStyle(Palette.muted)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(Palette.panel, in: Capsule())
                        .contentShape(Capsule())
                }
                .accessibilityLabel("Add reaction")
            }
        }
    }
}

/// The line under a tapped agent reply: time, a 13 pt ring and "N% context". No percent, time only.
struct ContextLineView: View {
    let time: String
    let percent: Int?

    var body: some View {
        HStack(spacing: 6) {
            Text(time).kithText(.code).foregroundStyle(Palette.muted)
            if let percent {
                ZStack {
                    Circle().stroke(Palette.ink.opacity(0.16), lineWidth: 2)
                    Circle().trim(from: 0, to: ContextLine.fraction(percent))
                        .stroke(Palette.ink, style: StrokeStyle(lineWidth: 2, lineCap: .butt))
                        .rotationEffect(.degrees(-90))
                }
                .frame(width: 13, height: 13)
                Text(ContextLine.label(percent: percent) ?? "").kithText(.code).foregroundStyle(Palette.muted)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// iPhone: a row renders again only when what it shows changed, so a reply being written
/// elsewhere in the chat skips it.
extension ChatRow: @MainActor Equatable {
    static func == (a: Self, b: Self) -> Bool {
        a.entry == b.entry && a.groupStart == b.groupStart && a.chat?.isGroup == b.chat?.isGroup
            && a.chat?.isWorking == b.chat?.isWorking && (a.onReply == nil) == (b.onReply == nil)
            && a.showsContext == b.showsContext && a.lateQuote == b.lateQuote && a.quoteOrigin == b.quoteOrigin
            && (a.onMakeTopic == nil) == (b.onMakeTopic == nil)
            && a.gistMode == b.gistMode && a.gistOpened == b.gistOpened && a.cardColumn == b.cardColumn
    }
}

/// What a taken-back message leaves in a room: no words, no actions.
struct UnsentLine: View {
    var body: some View {
        Text(RoomUnsend.unsentLine)
            .kithText(.secondary)
            .italic()
            .foregroundStyle(Palette.muted)
            .frame(maxWidth: .infinity)
    }
}
