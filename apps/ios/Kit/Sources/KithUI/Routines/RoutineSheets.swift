import KithKit
import SwiftUI

/// Cancel, the title and Save: the header of the small task sheets over Routines. Save is off while a save is in flight.
struct RoutineSheetHeader: View {
    let title: String
    var saveTitle = "Save"
    let canSave: Bool
    var saving = false
    let save: () -> Void
    @Environment(\.dismissModal) private var dismiss

    var body: some View {
        HStack {
            Button("Cancel") { dismiss() }
                .foregroundStyle(Palette.secondary)
            Spacer()
            Text(title).font(.system(size: 15, weight: .semibold)).foregroundStyle(Palette.text)
            Spacer()
            Button(saveTitle, action: save)
                .fontWeight(.semibold)
                .foregroundStyle(canSave && !saving ? Palette.text : Palette.tertiary)
                .disabled(!canSave || saving)
        }
        .buttonStyle(.plain)
        .font(.system(size: 15))
        .padding(.horizontal, 20)
        .frame(height: 56)
    }
}

/// What a save or a remove hands back: kith's info (it replaces the agent page's) or its own words for why not.
@MainActor
func routineFinish(_ response: KithInfoResponse, kith: KithInfoStore?, changed: () -> Void) throws {
    guard response.info != nil else { throw ScheduleError(message: response.error ?? "kith has no answer") }
    kith?.adopt(response)
    changed()
}

private extension View {
    /// A text field in a panel, for the task and name boxes of the routine sheets.
    func routineBox() -> some View {
        textFieldStyle(.plain)
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

// MARK: Start when

/// Start when: changes when one routine runs. Pick a kind, fill what it needs, Save.
struct StartWhenSheet: View {
    let botId: String
    let job: KithSchedule
    var kith: KithInfoStore?
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var when = RoutineWhenModel()
    @State private var busy = false
    @State private var error: String?

    private var canSave: Bool { when.ready && !model.isOffline && !busy && job.isEditable }

    var body: some View {
        VStack(spacing: 0) {
            RoutineSheetHeader(title: "Start when", canSave: canSave, saving: busy, save: save)
            PageScroll(top: 8) {
                RoutineWhenFields(model: when)
                if model.isOffline { PageErrorLine("\(model.computer.name) is offline. Connect to save.") }
                if let error { PageErrorLine(error) }
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .foregroundStyle(Palette.text)
        .background(Palette.background)
        .task { await when.load(job: job, client: model.client) }
        .task(id: when.draft) {
            guard when.loaded else { return }
            do { try await Task.sleep(for: .milliseconds(300)) } catch { return }
            await when.check(client: model.client)
        }
    }

    private func save() {
        guard canSave, let client = model.client else { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                let saved = try await client.kithScheduleSave(botId: botId, id: job.id, task: job.task, draft: when.draft, name: job.name,
                                                              timeout: job.timeout)
                try routineFinish(saved.response, kith: kith, changed: changed)
                dismiss()
            } catch { self.error = error.localizedDescription }
        }
    }
}

// MARK: Edit the task

/// The Do of one routine: its name, its task in its own words and the time limit. Saves with the routine's schedule as it is.
struct EditRoutineSheet: View {
    let botId: String
    let job: KithSchedule
    var kith: KithInfoStore?
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @State private var when = RoutineWhenModel()
    @State private var name: String
    @State private var task: String
    @State private var timeLimit: String
    @State private var busy = false
    @State private var error: String?
    @FocusState private var typing: Bool

    init(botId: String, job: KithSchedule, kith: KithInfoStore? = nil, changed: @escaping () -> Void = {}) {
        self.botId = botId
        self.job = job
        self.kith = kith
        self.changed = changed
        _name = State(initialValue: job.name ?? "")
        _task = State(initialValue: job.task)
        _timeLimit = State(initialValue: job.timeout.map(String.init) ?? "")
    }

    private var trimmedTask: String { task.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var timeout: Int? {
        let text = timeLimit.trimmingCharacters(in: .whitespaces)
        return text.isEmpty ? nil : Int(text)
    }

    private var timeoutValid: Bool {
        let text = timeLimit.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return true }
        guard let seconds = Int(text) else { return false }
        return (60...86_400).contains(seconds)
    }

    private var canSave: Bool { !trimmedTask.isEmpty && when.ready && timeoutValid && !model.isOffline && !busy && job.isEditable }

    var body: some View {
        VStack(spacing: 0) {
            RoutineSheetHeader(title: "Edit routine", canSave: canSave, saving: busy, save: save)
            PageScroll(top: 8) {
                PageSection("Do") {
                    VStack(alignment: .leading, spacing: 10) {
                        TextField("Task", text: $task, prompt: Text("What should the agent do each time it runs?").foregroundStyle(Palette.tertiary), axis: .vertical)
                            .lineLimit(3...8).routineBox().focused($typing)
                        TextField("Name", text: $name, prompt: Text("Name (optional)").foregroundStyle(Palette.tertiary))
                            .routineBox().focused($typing)
                    }
                }
                PageSection("Limit") {
                    VStack(alignment: .leading, spacing: 8) {
                        TextField("Time limit", text: $timeLimit, prompt: Text("No time limit").foregroundStyle(Palette.tertiary))
                            .keyboardType(.numberPad).routineBox().focused($typing)
                        if timeoutValid {
                            PageFooter("Seconds. A run is stopped after this long.")
                        } else {
                            PageErrorLine("Enter a whole number of seconds from 60 to 86400")
                        }
                    }
                }
                if let reason = whenProblem { PageErrorLine(reason) }
                if model.isOffline { PageErrorLine("\(model.computer.name) is offline. Connect to save.") }
                if let error { PageErrorLine(error) }
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .foregroundStyle(Palette.text)
        .background(Palette.background)
        .task { await when.load(job: job, client: model.client) }
        .task(id: when.draft) {
            guard when.loaded else { return }
            do { try await Task.sleep(for: .milliseconds(300)) } catch { return }
            await when.check(client: model.client)
        }
    }

    /// The routine's own schedule could not be read back by the host, so it can't be saved here.
    private var whenProblem: String? { when.previewError.map { "Couldn't read when this runs: \($0)" } }

    private func save() {
        guard canSave, let client = model.client else { return }
        typing = false
        busy = true
        error = nil
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            defer { busy = false }
            do {
                let saved = try await client.kithScheduleSave(botId: botId, id: job.id, task: trimmedTask, draft: when.draft,
                                                              name: trimmedName.isEmpty ? nil : trimmedName, timeout: timeout)
                try routineFinish(saved.response, kith: kith, changed: changed)
                dismiss()
            } catch { self.error = error.localizedDescription }
        }
    }
}

// MARK: New routine

/// New routine: who runs it, when, and what it does, in that order so it reads as a sentence. From an agent's page the
/// agent is known and the Who part is left out.
struct NewRoutineSheet: View {
    let agents: [Bot]
    /// The agent whose page this is; nil on You, where the person picks.
    let fixedAgent: String?
    var kith: KithInfoStore?
    /// Closes the agent's sheet when the person leaves for its chat from its page.
    var leave: (() -> Void)?
    var changed: () -> Void = {}
    @Environment(BotStore.self) private var model
    @Environment(AccountStore.self) private var accounts: AccountStore?
    @Environment(\.dismissModal) private var dismiss
    @State private var agentId: String
    @State private var when = RoutineWhenModel()
    @State private var task = ""
    @State private var name = ""
    @State private var busy = false
    @State private var error: String?
    /// The id the routine is saved under: made once, so a second tap or a retry replaces rather than adds.
    @State private var newId: String?
    @FocusState private var typing: Bool

    init(agents: [Bot], fixedAgent: String? = nil, kith: KithInfoStore? = nil, leave: (() -> Void)? = nil, changed: @escaping () -> Void = {}) {
        self.agents = agents
        self.fixedAgent = fixedAgent
        self.kith = kith
        self.leave = leave
        self.changed = changed
        _agentId = State(initialValue: fixedAgent ?? agents.first?.id ?? "")
    }

    private var trimmedTask: String { task.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var agent: Bot? { agents.first { $0.id == agentId } ?? model.bots[agentId] }
    private var canSave: Bool { !trimmedTask.isEmpty && !agentId.isEmpty && when.ready && !model.isOffline && !busy }

    var body: some View {
        VStack(spacing: 0) {
            RoutineSheetHeader(title: "New routine", canSave: canSave, saving: busy, save: save)
            PageScroll(top: 8) {
                if fixedAgent == nil { who }
                PageSection("When") { RoutineWhenFields(model: when) }
                PageSection("Do") {
                    VStack(alignment: .leading, spacing: 10) {
                        TextField("Task", text: $task, prompt: Text("What should the agent do each time it runs?").foregroundStyle(Palette.tertiary), axis: .vertical)
                            .lineLimit(3...8).routineBox().focused($typing)
                        TextField("Name", text: $name, prompt: Text("Name (optional)").foregroundStyle(Palette.tertiary))
                            .routineBox().focused($typing)
                    }
                }
                if let agent {
                    PageRow(title: "Rather say it?", subtitle: "Ask \(agent.name) in its chat", trailing: .chevron, open: ask) {
                        TileIcon(systemName: "bubble.left")
                    }
                }
                if model.isOffline { PageErrorLine("\(model.computer.name) is offline. Connect to save.") }
                if let error { PageErrorLine(error) }
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .foregroundStyle(Palette.text)
        .background(Palette.background)
        .task { await when.load(job: nil, client: model.client) }
        .task(id: when.draft) {
            guard when.loaded else { return }
            do { try await Task.sleep(for: .milliseconds(300)) } catch { return }
            await when.check(client: model.client)
        }
    }

    private var who: some View {
        PageSection("Who runs it") {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(agents) { bot in
                        let on = bot.id == agentId
                        Button { agentId = bot.id } label: {
                            VStack(spacing: 6) {
                                BotAvatar(bot: bot, size: 52)
                                    .overlay(alignment: .bottomTrailing) {
                                        if on {
                                            Image(systemName: "checkmark").font(.system(size: 10, weight: .bold)).foregroundStyle(Palette.background)
                                                .frame(width: 20, height: 20).background(Palette.text, in: Circle())
                                                .overlay(Circle().strokeBorder(Palette.background, lineWidth: 2))
                                                .offset(x: 4, y: 4)
                                        }
                                    }
                                Text(bot.name).font(.footnote.weight(on ? .semibold : .regular)).foregroundStyle(on ? Palette.text : Palette.secondary)
                                    .lineLimit(1)
                            }
                            .frame(width: 76)
                            .padding(.vertical, 8)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(PressScale())
                        .accessibilityAddTraits(on ? .isSelected : [])
                    }
                }
                .padding(.horizontal, 4)
            }
        }
    }

    /// Rather than fill the form: the agent's chat, with the start of the sentence in its box.
    private func ask() {
        RoutineChat.open(botId: agentId, text: "I want a routine that ", model: model, accounts: accounts, dismiss: dismiss, leave: leave)
    }

    private func save() {
        guard canSave, let client = model.client else { return }
        typing = false
        busy = true
        error = nil
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let id = newId ?? KithScheduleEdit.newId(name: trimmedName)
        newId = id
        let bot = agentId
        Task {
            defer { busy = false }
            do {
                let saved = try await client.kithScheduleSave(botId: bot, id: id, task: trimmedTask, draft: when.draft,
                                                              name: trimmedName.isEmpty ? nil : trimmedName, timeout: nil)
                try routineFinish(saved.response, kith: kith, changed: changed)
                dismiss()
            } catch { self.error = error.localizedDescription }
        }
    }
}
