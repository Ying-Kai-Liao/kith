import KithKit
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// Never publishes: each part is `@Observable`, so a body follows only what it reads.
@MainActor
final class ComposerParts: ObservableObject {
    let photoPicker = PhotoPickerPresenter()
    let paste = PasteAvailability()
    let dictation = Dictation()
}

/// The message box under a chat or a thread: send, or stop while the bot (or the
/// group) is working there. In a group, typing `@` suggests its bots; with one bot, a
/// leading `/` lists its commands.
struct Composer: View {
    let botId: String
    /// Replies go to the thread on this message.
    var thread: String?
    /// Starts a voice call; while the box is empty it takes the send button's place.
    var onCall: (() -> Void)?
    /// Interrupts the bot while it is speaking in a voice call.
    var onInterrupt: (() -> Void)?
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The field owns its text; the store only keeps a copy. A field bound straight to the
    /// store loses a hardware keyboard's IME composition (Zhuyin, Pinyin, Kana) on iPad.
    @State private var draft = ""
    @State private var fresh = false
    @State private var proposedCorrection: String?
    @State private var pinnedMember: String?
    private var draftThread: String? { fresh ? "new-chat" : thread }
    private var direct: Bool { bot?.isGroup == false && model.myRooms[botId] == nil && onInterrupt == nil }
    private var followUp: Bool {
        direct && model.isOwner && model.connection == .online && working && destination?.newTask != true
    }
    private var steerId: String? {
        let lane = thread ?? destination?.into?.id
        guard followUp, !isEmpty, bot?.status == "working", bot?.isWorking(in: botId, thread: lane) == true else { return nil }
        return ChatCorrection.target(model.allEntries(botId), thread: lane)
    }
    /// Files going out with the next message.
    @State private var files: [OutgoingFile] = []
    @State private var pickingFiles = false
    @State private var pickingCamera = false
    /// The box's reference-type state, made once per box. An object made in a `@State` default is new on every init, which
    /// makes SwiftUI see a changed Composer and run its body each time the chat's body runs, as it does when a picker opens.
    @StateObject private var parts = ComposerParts()
    private var photoPicker: PhotoPickerPresenter { parts.photoPicker }
    private var paste: PasteAvailability { parts.paste }
    private var dictation: Dictation { parts.dictation }
    @FocusState private var focused: Bool
    /// The box when dictation started; the words heard go after it.
    @State private var dictatedAfter = ""

    /// A send waiting on a take-over from the terminal: the box holds still until it is done.
    @State private var taking = false
    /// In a group: the turns this message gives the room. Each message starts at the standard number; it never sticks.
    @State private var turns = Turns.standard

    private var bot: Bot? { model.bots[botId] }
    private var tasks: Bool { thread == nil && bot?.usesTasks == true }
    /// Where the chat's one box sends: the task a Reply picked, else the one the host would go on with. nil outside a
    /// bot's main chat.
    private var destination: TaskDestination? { tasks ? model.destination(botId) : nil }
    /// A message goes on with this task: "working" is that task's.
    private var place: String? { thread ?? (tasks ? destination?.into?.id ?? Tasks.current(in: model.chat(botId))?.id : nil) }
    private var working: Bool {
        guard !fresh, let bot, model.showsWorking(bot) else { return false }
        return bot.isWorking(in: botId, thread: place) == true || (tasks && bot.isWorking(in: botId, thread: nil) == true)
    }
    /// The run in progress in this room, whose line (with its Stop) sits above the box.
    private var openConversation: RoomConversation? {
        bot?.isGroup == true ? model.roomConversations.open(chat: botId, lane: thread) : nil
    }

    /// The task threads of this chat that work now (their roots), newest first: the live line over the box is theirs.
    private var workingTasks: [String] {
        guard tasks, !fresh, let bot else { return [] }
        let lanes = Set((bot.workingLanes ?? []).filter { $0.chat == botId }.compactMap(\.thread))
        guard !lanes.isEmpty else { return [] }
        let known = model.chat(botId).filter { lanes.contains($0.id) }.reversed().map(\.id)
        return known + lanes.subtracting(known).sorted()
    }

    private var isEmpty: Bool { draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && files.isEmpty }

    private var canSend: Bool {
        // Offline computers still take messages when the relay can hold them for it (text only).
        !taking && !isEmpty && (model.connection == .online || (model.canQueue && files.isEmpty && !fresh && turns == Turns.standard))
    }

    private var canAttach: Bool { bot != nil }

    /// An invited person's group: the agents in the room, and the one the box is tagged for (the one who spoke last) until she
    /// @'s another. Her @ of an agent she wasn't given is allowed: the owner is asked once (the host holds it).
    private var memberAgents: [GroupAgent] { model.myRooms[botId] != nil && thread == nil ? model.groupAgents(botId) : [] }
    private var memberTag: GroupAgent? {
        guard !memberAgents.isEmpty, !memberAgents.contains(where: { MemberRoomLogic.mentions(draft, agent: $0.name) }) else { return nil }
        // A person picked from the list: the message is for them until their name is taken out again.
        if holdsPerson(draft) { return nil }
        // Replying to an agent's message tags that agent; a typed @ (above) still wins.
        if let replied = model.replyQuotes[botId], replied.kind == "agent", let hit = memberAgents.first(where: { $0.id == replied.data.author }) { return hit }
        if let pinnedMember, let tag = memberAgents.first(where: { $0.id == pinnedMember }) { return tag }
        return MemberGroupLogic.defaultTag(entries: model.chat(botId), agents: memberAgents)
    }

    /// Kept where the chosen tag is, so it survives leaving the chat with the draft.
    private static let personPrefix = "person:"

    private func holdsPerson(_ text: String) -> Bool {
        guard let pinnedMember, pinnedMember.hasPrefix(Self.personPrefix) else { return false }
        return text.contains(pinnedMember.dropFirst(Self.personPrefix.count))
    }

    /// What an invited person's welcome says to try, until her first message in this chat. Never in a thread.
    private var starters: [String] {
        guard thread == nil, let welcome = model.myRooms[botId]?.welcome ?? bot?.welcome else { return [] }
        let sent = WelcomeLogic.hasSent(botId) || model.chat(botId).contains { $0.kind == "user" }
        return WelcomeLogic.showsStarters(welcome.starters, sent: sent) ? welcome.starters.filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty } : []
    }

    /// A tapped chip goes out as her own message (to the agent she last spoke to, in a group); nothing runs by itself.
    private func sendStarter(_ text: String) {
        guard model.connection == .online || model.canQueue else { return }
        let tagged = memberTag.map { MemberGroupLogic.tagged(text, tag: $0, agents: memberAgents) } ?? text
        withAnimation(Motion.reduced(Motion.conversation, reduceMotion)) {
            model.send(tagged, to: botId, budget: bot?.isGroup == true ? turns : nil)
        }
    }

    private var placeholder: String {
        let name = bot?.name ?? ""
        if fresh { return "Start a new chat with " + name + "…" }
        if thread != nil { return "Reply…" }
        if let tag = memberTag { return "Tell \(tag.name)…" }
        if withPeople { return "Message, or @ a name" }
        if bot?.isGroup == true { return "Message everyone · @ to ask one bot" }
        if followUp { return "Queue a message for \(name)" }
        return "Tell \(name)…"
    }

    /// The `@partial` being typed at the end, if any.
    private var mentionQuery: String? {
        if withPeople { return MentionList.query(draft) }
        guard bot?.isGroup == true, let at = draft.lastIndex(of: "@") else { return nil }
        let query = draft[draft.index(after: at)...]
        if at > draft.startIndex, !draft[draft.index(before: at)].isWhitespace { return nil }
        return query.contains(where: \.isNewline) || query.count > 24 ? nil : String(query)
    }

    /// A group with other people in it, where the list offers them too.
    private var withPeople: Bool { bot?.isGroup == true && model.hasPeople(botId) }

    private var mentionable: [Bot] {
        guard let bot, bot.isGroup, !withPeople else { return [] }
        return model.members(of: bot)
    }

    private var choices: [MentionList.Choice] { withPeople ? model.mentionChoices(botId) : [] }

    private var choiceSuggestions: [MentionList.Choice] {
        guard withPeople, let query = mentionQuery else { return [] }
        return MentionList.filtered(choices, query: query)
    }

    private var suggestions: [Bot] {
        guard let query = mentionQuery else { return [] }
        return mentionable.filter {
            query.isEmpty || $0.name.localizedCaseInsensitiveContains(query)
        }
    }

    /// The bot's `/` commands while the draft is `/partial`.
    private var commands: [SlashCommand] {
        guard let query = SlashCommands.query(draft) else { return [] }
        return SlashCommands.list(for: bot, query: query, skills: model.installedSkills)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let conversation = openConversation {
                RoomLiveLineView(conversation: conversation) { model.stop(botId, thread: thread) }
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if !commands.isEmpty {
                CommandList(commands: commands, pick: run)
                    .padding(.horizontal, 16)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            let named = choiceSuggestions
            if !named.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(named) { choice in
                            SuggestionChip(title: choice.name, style: choice.isPerson ? .person : .agent) {
                                MentionChoiceFace(choice: choice, room: botId)
                            } action: {
                                pick(choice)
                            }
                        }
                    }
                    .padding(.horizontal, 16)
                }
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if !suggestions.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(suggestions) { member in
                            SuggestionChip(title: member.name) {
                                CharacterAvatar(bot: member, size: 18, animated: false)
                            } action: {
                                mention(member)
                            }
                        }
                    }
                    .padding(.horizontal, 16)
                }
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if fresh && isEmpty {
                StarterChips(starters: ["Get up to speed", "Plan a change", "Bring in a team"]) { title in
                    switch title {
                    case "Plan a change": draft = "Help me plan "
                    case "Bring in a team": draft = "I’d like a team to help with "
                    default: draft = "Summarize the project and any open questions."
                    }
                    focused = true
                }
            } else if !fresh && !starters.isEmpty {
                StarterChips(starters: starters, send: sendStarter)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if let first = workingTasks.first {
                TaskLiveLine(bot: bot, more: workingTasks.count - 1, stopping: model.isStopping(botId, thread: first)) {
                    model.stop(botId, thread: first)
                }
                .padding(.horizontal, KithSpacing.gutter)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            dock
        }
        .animation(Motion.layout, value: suggestions.map(\.id))
        .animation(Motion.layout, value: choiceSuggestions.map(\.id))
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: starters)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: workingTasks.first)
        .animation(Motion.layout, value: commands.map(\.id))
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: openConversation?.conversation)
    }

    /// The chat box: the redesign's `ChatDock`, with this composer's features in its slots and bindings.
    private var dock: some View {
        ChatDock(text: $draft, placeholder: placeholder, showsCall: onCall != nil, hasAttachment: !files.isEmpty,
                 onSend: { submit() }, onMic: toggleDictation,
                 onCall: {
                     // The call takes the microphone.
                     dictation.stop()
                     onCall?()
                 },
                 onPhotos: { photoPicker.open() },
                 onCamera: {
                     if ChatCameraPicker.isAvailable { pickingCamera = true } else { model.lastError = "This device has no camera." }
                 },
                 onFiles: { pickingFiles = true },
                 extraActions: extraActions, micListening: dictation.listening, micWithText: true, canSend: canSend,
                 showsPlus: canAttach, stop: stop, turns: bot?.isGroup == true && thread == nil ? $turns : nil, focus: $focused,
                 tools: AnyView(chatTools), queue: followUp) {
            accessory
        }
        .disabled(taking)
        .confirmationDialog("Restart the current request with your correction?", isPresented: Binding(
            get: { proposedCorrection != nil }, set: { if !$0 { proposedCorrection = nil } }
        ), titleVisibility: .visible) {
            if let target = proposedCorrection {
                Button("Restart with correction") { submit(steer: target) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Queued messages will stay in line. If the request has finished, this will be sent as a follow-up.")
        }
        .animation(Motion.layout, value: files.map(\.id))
        .dropDestination(for: PickedFile.self) { picked, _ in
            guard canAttach else { return false }
            append(picked.map(\.file))
            return true
        }
        .fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { add(urls) }
        }
        .attachmentPhotoPicker(photoPicker) { items in Task { await addPhotos(items) } }
        .tracksPaste(paste)
        // Replying to a message puts the cursor in the box.
        .onChange(of: model.replyQuotes[botId]?.id) { _, id in if id != nil { focused = true } }
        // A task's Reply or a take-over picks where the message goes: the cursor follows, as on the Mac.
        .onChange(of: model.taskTargets[botId]) { _, target in if target != nil { focused = true } }
        .fullScreenCover(isPresented: $pickingCamera) {
            ChatCameraPicker { data in append(HomeAttachments.photos([data])) }.ignoresSafeArea()
        }
        .padding(.top, 6)
        .padding(.bottom, 8)
        .onChange(of: [botId, thread], initial: true) {
            dictation.stop()
            fresh = false
            pinnedMember = model.composerDraft(for: botId, thread: "default-member")
            files = []
            restoreDraft()
        }
        .onAppear { if DemoScreens.name == "room-turns" { turns = 25 } }
        .onDisappear { dictation.stop() }
        .onChange(of: draft) { _, value in
            model.setComposerDraft(value, for: botId, thread: draftThread)
            if thread == nil, model.myRooms[botId] != nil {
                if value.isEmpty { pinnedMember = nil } else if !holdsPerson(value) { pinnedMember = memberTag?.id }
                model.setComposerDraft(pinnedMember ?? "", for: botId, thread: "default-member")
            }
            // Starting a command: list the computer's skills again.
            if value == "/", bot?.isGroup == false { Task { await model.refreshPlugins() } }
        }
        .onChange(of: model.routineDrafts[botId]) { _, value in
            guard thread == nil, let value else { return }
            draft = draft.isEmpty ? value : draft + "\n" + value
            model.routineDrafts.removeValue(forKey: botId)
            focused = true
        }
    }

    private func restoreDraft() {
        draft = model.composerDraft(for: botId, thread: draftThread)
    }

    private func switchDraft() {
        model.setComposerDraft(draft, for: botId, thread: draftThread)
        fresh.toggle()
        restoreDraft()
        focused = true
    }

    @ViewBuilder private var chatTools: some View {
        if direct {
            if tasks && model.isOwner {
                Button(action: switchDraft) {
                    Image(systemName: fresh ? "arrow.uturn.left" : "square.and.pencil").frame(minWidth: 44, minHeight: 44)
                }
                .foregroundStyle(Palette.ink)
                .accessibilityLabel(fresh ? "Back to conversation" : "New chat")
                .disabled(!files.isEmpty || dictation.listening)
            }
            if let id = steerId {
                Button("Steer") { proposedCorrection = id }
                    .font(.subheadline.weight(.semibold)).lineLimit(1)
                    .frame(minWidth: 44, minHeight: 44).disabled(!canSend)
            }
        } else if withPeople, !choices.isEmpty {
            Menu {
                ForEach(choices) { choice in
                    Button(choice.name) { pick(choice) }
                }
            } label: {
                Image(systemName: "at").font(.body.weight(.medium)).frame(width: 44, height: 44)
            }
            .accessibilityLabel("Mention")
            .foregroundStyle(Palette.ink)
        } else if !mentionable.isEmpty {
            Menu {
                ForEach(mentionable) { member in
                    Button(member.name) {
                        if mentionQuery != nil && !suggestions.isEmpty {
                            mention(member)
                        } else {
                            if draft.last?.isWhitespace == false { draft += " " }
                            draft += "@" + member.name + " "
                            focused = true
                        }
                    }
                }
            } label: {
                Image(systemName: "at").font(.body.weight(.medium)).frame(width: 44, height: 44)
            }
            .accessibilityLabel("Mention an agent")
            .foregroundStyle(Palette.ink)
        }
    }

    /// Paste joins Photos / Camera / Files in the + menu.
    private var extraActions: [ChatDockAction] {
        guard canAttach else { return [] }
        var items: [ChatDockAction] = []
        if paste.available {
            items.append(ChatDockAction("Paste", systemImage: "doc.on.clipboard") { pasteFiles() })
        }
        return items
    }

    /// Above the field, inside the dock: the quoted message, who the message goes to and the files going out. One 10 pt inset
    /// for all three; the stack alone carries the top padding.
    @ViewBuilder private var accessory: some View {
        if fresh || quote != nil || memberTag != nil || !files.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                if fresh {
                    HStack {
                        Label("New chat", systemImage: "square.and.pencil")
                        Spacer()
                        Button("Back to conversation", action: switchDraft).disabled(!files.isEmpty || dictation.listening)
                    }.font(.footnote.weight(.medium)).padding(.horizontal, 16)
                }
                if let quote, let replied = model.replyQuotes[botId] {
                    ReplyQuoteCard(quote: quote, name: model.replyName(of: replied), mine: replied.kind == "user" && model.speakerName(of: replied) == nil) {
                        model.replyQuotes[botId] = nil
                    }
                    .padding(.horizontal, 10)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                }
                if let tag = memberTag {
                    memberTagChip(tag).transition(.move(edge: .bottom).combined(with: .opacity))
                }
                if !files.isEmpty {
                    fileChips.transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .padding(.top, 8)
        }
    }

    /// The @tag over the field: who the message goes to when it @'s no one.
    private func memberTagChip(_ tag: GroupAgent) -> some View {
        HStack(spacing: 5) {
            PersonChatAgentFace(agent: tag.id, name: tag.name, size: 16, color: model.bots[tag.id]?.avatarColor ?? "")
            Text("@\(tag.name)").kithText(.secondary).fontWeight(.semibold).foregroundStyle(Palette.ink)
        }
        .padding(.horizontal, 9).padding(.vertical, 4)
        .background(Palette.panel, in: Capsule())
        .padding(.horizontal, 10)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Sending to \(tag.name)")
    }

    /// Beside the mic while the box is empty: cut the voice off in a call, or stop the bot's work here.
    private var stop: ChatDockStop? {
        if let onInterrupt { return ChatDockStop("Interrupt", urgent: true, action: onInterrupt) }
        // The live line above the box carries the group's Stop while its run is open.
        // A task's Stop is on its card; a turn in the chat's own lane has no card, so its Stop stays here.
        if working, openConversation == nil, !tasks || bot?.isWorking(in: botId, thread: nil) == true {
            return ChatDockStop("Stop") { model.stop(botId, thread: tasks ? nil : place) }
        }
        // A person's room has no live state for them: Stop while a turn their own message started may run. The host stops
        // only theirs, so a stale guess stops nothing and says nothing.
        if model.myRooms[botId] != nil, MemberRoomLogic.ownTurnMayRun(entries: model.allEntries(botId), thread: thread) {
            return ChatDockStop("Stop") { model.stop(botId, thread: thread) }
        }
        return nil
    }

    /// The mic starts recording; while it records the same slot is its Stop, which leaves the words to edit.
    private func toggleDictation() {
        if dictation.listening {
            dictation.stop()
            focused = true
        } else {
            dictatedAfter = draft
            Task { await dictation.start { said in draft = Dictation.join(dictatedAfter, said) } }
        }
    }

    /// The line being replied to (main chat only; a thread has its own box).
    private var quote: String? { !fresh && thread == nil ? model.replyQuotes[botId].flatMap(ReplyQuote.line(of:)) : nil }

    private var fileChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(files) { file in
                    ComposerAttachment(file: file) {
                        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) {
                            files.removeAll { $0.id == file.id }
                        }
                    }
                }
            }
            .padding(.horizontal, 10)
        }
    }

    private func add(_ urls: [URL]) {
        append(urls.compactMap { url in
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            return (try? Data(contentsOf: url, options: .mappedIfSafe)).map { OutgoingFile.prepared(name: url.lastPathComponent, data: $0) }
        })
    }

    private func append(_ new: [OutgoingFile]) {
        guard canAttach else { return }
        for file in new {
            guard file.data.count <= OutgoingFile.maxSize else {
                model.lastError = "\(file.name) is larger than 100 MB."
                continue
            }
            files.append(file)
        }
    }

    /// Images (or files) on the clipboard become attachments.
    private func pasteFiles() {
        let providers = UIPasteboard.general.itemProviders
        Task { append(await PickedFile.load(providers)) }
    }

        /// Photos go out as JPEG: HEIC isn't something every agent can read.
        private func addPhotos(_ items: [PhotosPickerItem]) async {
            let stamp = Int(Date.now.timeIntervalSince1970)
            var picked: [OutgoingFile] = []
            for (i, item) in items.enumerated() {
                guard let data = try? await item.loadTransferable(type: Data.self),
                      let jpeg = ImageData.jpeg(data) else { continue }
                picked.append(OutgoingFile(name: "photo-\(stamp)-\(i + 1).jpg", data: jpeg))
            }
            append(picked)
        }

    /// Types the pick over the `@partial` being typed, else after what is there.
    private func pick(_ choice: MentionList.Choice) {
        // Read before the commit, which can change the letters the list was narrowed by.
        let replaces = !choiceSuggestions.isEmpty
        Composing.commit { insert(choice, replaces: replaces) }
    }

    private func insert(_ choice: MentionList.Choice, replaces: Bool) -> String {
        let typed = MentionList.insertion(choice, agents: model.mentionAgentNames(botId))
        // Before the text changes, so the tag over an invited person's box goes with it.
        if choice.isPerson, model.myRooms[botId] != nil { pinnedMember = Self.personPrefix + choice.name }
        if replaces, let at = draft.lastIndex(where: MentionList.isSign) {
            draft = String(draft[..<at]) + typed
        } else {
            if draft.last?.isWhitespace == false { draft += " " }
            draft += typed
        }
        focused = true
        return draft
    }

    private func mention(_ member: Bot) {
        guard let at = draft.lastIndex(of: "@") else { return }
        draft = String(draft[..<at]) + "@\(member.name) "
        focused = true
    }

    private func run(_ command: SlashCommand) {
        switch command.action {
        case .skill(let id):
            draft = "/\(id) "
        }
        focused = true
    }

    private func submit(steer: String? = nil) {
        // Send while recording: the recording ends and what it heard goes with the message.
        dictation.stop()
        guard canSend, !taking else { return }
        let destination = fresh ? nil : self.destination
        let into = destination?.into
        let delivery: ChatDelivery? = followUp ? (steer.map(ChatDelivery.steer) ?? .queue) : nil
        model.setComposerDraft(draft, for: botId, thread: draftThread)
        if let tag = memberTag { model.setComposerDraft(MemberGroupLogic.tagged(draft, tag: tag, agents: memberAgents), for: botId, thread: thread) }
        let send = {
            withAnimation(Motion.reduced(Motion.conversation, reduceMotion)) {
                guard model.sendComposerDraft(to: botId, thread: thread, into: into?.id, files: files,
                                               newTask: fresh || destination?.newTask == true,
                                               budget: bot?.isGroup == true ? turns : nil,
                                               delivery: delivery, fresh: fresh) else { return }
                turns = Turns.standard
                if fresh {
                    fresh = false
                    restoreDraft()
                } else {
                    if destination?.newTask == true { model.taskTargets[botId] = nil }
                    draft = ""
                }
                files = []
            }
        }
        guard let into, Tasks.takesOver(into.data.thread, picked: destination?.picked == true) else { return send() }
        // A picked task an idle terminal holds is taken over first; if that fails the text stays here, never sent as a new task.
        taking = true
        Task {
            let failure = await Tasks.sendIn(into.data.thread, picked: true, takeOver: {
                _ = try await model.ready().takeOverThread(botId: botId, threadId: into.id)
            }, send: send)
            taking = false
            if let failure {
                let why = (failure as? ThreadWriterError)?.errorDescription ?? failure.localizedDescription
                model.lastError = "Couldn't take over from the terminal, so nothing was sent (\(why)). Your message is still in the box."
            }
        }
    }
}

/// An input method's half-typed text in the box with focus.
@MainActor enum Composing {
    /// Commits half-typed pinyin, then changes the text one turn later and writes it into the field as well: a SwiftUI
    /// field that has just been composing does not show a change to its binding, and the next key puts its own letters
    /// back over the name a person tapped.
    static func commit(
        _ unmark: () -> Void = {
            UIApplication.shared.sendAction(#selector(UITextInput.unmarkText), to: nil, from: nil, for: nil)
        },
        show: @escaping @MainActor (String) -> Void = { text in
            UIApplication.shared.sendAction(#selector(UIResponder.kithShow), to: nil, from: text as NSString, for: nil)
        },
        then change: @escaping @MainActor () -> String
    ) {
        unmark()
        Task { @MainActor in show(change()) }
    }

    static func show(_ text: String, in view: UITextView) {
        guard view.text != text else { return }
        view.text = text
        view.delegate?.textViewDidChange?(view)
    }
}

extension UIResponder {
    @objc fileprivate func kithShow(_ text: NSString) {
        guard let view = self as? UITextView else { return }
        Composing.show(text as String, in: view)
    }
}

extension UIResponder {
    @objc fileprivate func kithEndComposing() { Self.endComposing(self) }

    static func endComposing(_ responder: UIResponder) {
        guard let input = responder as? UITextInput, input.markedTextRange != nil else { return }
        input.unmarkText()
        if let view = responder as? UITextView { view.delegate?.textViewDidChange?(view) }
    }
}

/// How a chip writes its name: in a group with people, a person's in Inter and an agent's in Nunito.
private enum SuggestionStyle { case plain, person, agent }

/// One suggestion above the box: a bot or a person to @mention.
private struct SuggestionChip<Icon: View>: View {
    let title: String
    var style = SuggestionStyle.plain
    @ViewBuilder let icon: Icon
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                icon
                switch style {
                case .plain: Text(title).kithText(.secondary).foregroundStyle(Palette.ink)
                case .person: Text(title).font(KithFonts.inter(KithText.secondary.size, semibold: true, relativeTo: KithText.secondary.style)).foregroundStyle(Palette.ink)
                case .agent: Text(title).kithText(.agentName).foregroundStyle(Palette.ink)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(Palette.panel, in: Capsule())
        }
        .buttonStyle(PressScale())
    }
}
