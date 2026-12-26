import KithKit
import SwiftUI

/// What the file sheet opens: one memory file, near a line when it came from a search hit.
struct HqMemoryTarget: Identifiable, Hashable {
    let shared: Bool
    let name: String
    var line: Int?
    var id: String { "\(shared ? "shared" : "agent"):\(name):\(line ?? 0)" }
}

/// An hq agent's Memory page on the v5 inner-page shell: Notes (About you first, then the agent's own files),
/// Forget a fact, and one History row that opens the change list as its own page. `back` is the previous page's name;
/// nil makes it a sheet's first page with Close. `leave` is Back for a page swapped in by state (the agent sheet).
struct HqMemoryPage: View {
    let botId: String
    let kith: KithInfoStore?
    var back: String?
    var leave: (() -> Void)?
    @Environment(BotStore.self) private var host
    @State private var store: HqMemoryStore?
    @State private var target: HqMemoryTarget?
    @State private var undoing: HqTidyUp?
    @State private var fact = ""
    @State private var forgotten: String?
    #if DEBUG
    @State private var showHistory = DemoScreens.name == "agent-memory-history"
    #else
    @State private var showHistory = false
    #endif

    var body: some View {
        Group {
            if showHistory, let store {
                historyPage(store)
            } else {
                notesPage
            }
        }
        // Memory changes anywhere (the agent, a tidy-up, another device) move the bot's `memoryRev`: read again.
        .task(id: "\(botId)-\(host.bots[botId]?.memoryRev ?? 0)") {
            var current = store ?? HqMemoryStore(botId: botId) { try await host.ready() }
            #if DEBUG
            if store == nil, DemoScreens.name?.hasPrefix("agent-memory") == true { current = HqMemoryStore.demo(botId: botId) }
            #endif
            store = current
            await current.load()
        }
        .kithSheet(item: $target) { target in
            if let store { HqMemoryFileView(store: store, target: target) }
        }
        .kithDialog("Undo this tidy?", isPresented: Binding(get: { undoing != nil }, set: { if !$0 { undoing = nil } }),
                      message: "Puts back every file it changed. If one has changed since, nothing is undone.") {
            [DialogAction("Undo this tidy", destructive: true) {
                if let run = undoing { Task { await store?.undoTidy(run) } }
            }]
        }
    }

    private func open(_ file: HqMemoryFileEntry) {
        withAnimation(Motion.layout) { target = HqMemoryTarget(shared: file.shared, name: file.name) }
    }

    // MARK: notes

    private var notesPage: some View {
        InnerPage("Memory", root: back == nil, back: back) {
            TileIcon(systemName: "brain").frame(width: 36, height: 36)
        } context: {
            PageContextLine(host.isOffline ? "\(host.hostName) is offline" : host.hostName)
        } content: {
            if let store {
                if let error = store.writeError { PageErrorLine(error) }
                if let kith {
                    KithMemorySection(store: kith) { path, line in
                        // Only Markdown memory files open in the editor.
                        guard path.lowercased().hasSuffix(".md") else { return }
                        withAnimation(Motion.layout) { target = HqMemoryTarget(shared: false, name: path, line: line) }
                    }
                }
                PageSection("Notes") { notes(store) }
                PageSection("Forget a fact") {
                    forgetRow(store)
                    PageFooter(forgotten.map { "No agent will write “\($0)” to memory again. Lines already written stay until you edit them." } // pronoun-ok: about bots, agents or things
                               ?? "Keeps a fact out of every agent's memory from now on.")
                }
                // No section title: the row's own title says it.
                PageGrid {
                    PageRow(title: "History", subtitle: "Every change, with Undo", trailing: .chevron, open: { withAnimation(Motion.layout) { showHistory = true } }) {
                        TileIcon(systemName: "clock.arrow.circlepath")
                    }
                }
            } else {
                PageSkeleton(rows: 3)
            }
        }
        .onBack(leave)
    }

    @ViewBuilder private func notes(_ store: HqMemoryStore) -> some View {
        if let list = store.list {
            // What you've told your agents about you comes first: every agent reads it.
            let entries = list.shared + list.agent
            if entries.isEmpty {
                PageEmptyLine("No notes yet.", hint: "Notes appear as this agent learns.")
            } else {
                PageGrid {
                    ForEach(entries) { file in
                        PageRow(title: file.shared ? "About you" : PersonMemorySheet.noteTitle(file.name), subtitle: caption(file), trailing: .chevron, open: { open(file) }) {
                            TileIcon(systemName: file.shared ? "person.text.rectangle" : "doc.text")
                        }
                    }
                }
                PageFooter("About you is read by every agent. The rest is what this agent keeps in its own memory folder.")
            }
            if let error = store.listError { PageErrorLine(error, retry: { Task { await store.load() } }) }
        } else if let error = store.listError {
            PageErrorLine(error, retry: { Task { await store.load() } })
        } else {
            PageSkeleton(rows: 3)
        }
    }

    private func caption(_ file: HqMemoryFileEntry) -> String {
        // `user.md` and `MEMORY.md` are listed before they exist.
        if file.modified == 0 { return "Not created yet" }
        return "Changed \(Date(milliseconds: file.modified).formatted(.relative(presentation: .named)))"
    }

    // MARK: forget

    @ViewBuilder private func forgetRow(_ store: HqMemoryStore) -> some View {
        HStack(spacing: 8) {
            TextField("e.g. lives in Osaka", text: $fact)
                .textFieldStyle(.plain)
                .submitLabel(.done)
                .disabled(store.busy)
            Button("Forget") {
                let text = fact
                Task { if await store.forget(text) { forgotten = text.trimmingCharacters(in: .whitespacesAndNewlines); fact = "" } }
            }
            .buttonStyle(.plain)
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(Palette.accent)
            .disabled(store.busy || fact.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 48)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }

    // MARK: history

    private func historyPage(_ store: HqMemoryStore) -> some View {
        InnerPage("History", back: "Memory") {
            TileIcon(systemName: "clock.arrow.circlepath").frame(width: 36, height: 36)
        } context: {
            PageContextLine("Every change, with Undo")
        } content: {
            if let error = store.writeError { PageErrorLine(error) }
            if let error = store.tidyError {
                PageErrorLine(error, retry: { Task { await store.load() } })
            } else if let runs = store.tidyUps {
                if runs.isEmpty {
                    PageEmptyLine("Nothing tidied yet.", hint: "Tidy-ups appear after you chat with this agent and it has been idle for a few minutes.")
                }
                ForEach(runs) { run in tidyRun(run, store) }
                PageFooter("Once you've chatted and the agent has been idle for a few minutes, it tidies its notes. Each tidy can be undone.")
            } else {
                PageSkeleton(rows: 3)
            }
        }
        .onBack { withAnimation(Motion.layout) { showHistory = false } }
    }

    private func tidyRun(_ run: HqTidyUp, _ store: HqMemoryStore) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Tidy · \(Date(milliseconds: run.at).formatted(.relative(presentation: .named)))\(run.undone ? " · undone" : "")")
                    .font(.body.weight(.medium)).foregroundStyle(Palette.text)
                Spacer(minLength: 8)
                if !run.undone {
                    Button("Undo") { undoing = run }
                        .buttonStyle(.plain)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Palette.accent)
                        .disabled(store.busy)
                }
            }
            ForEach(Array(run.changes.enumerated()), id: \.offset) { _, change in changeRow(change) }
            ForEach(store.refusals[run.id] ?? [], id: \.file) { refusal in
                // Plain text, not PageFooter: its inset would indent it inside the card.
                Text("Left alone: \(noteName(refusal.file, shared: false)). \(refusal.reason)").font(.footnote).foregroundStyle(Palette.tertiary)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }

    private func changeRow(_ change: HqTidyUp.Change) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text("\(verb(change.kind)) · \(noteName(change.file, shared: change.shared))").font(.caption).foregroundStyle(Palette.secondary)
            if let was = change.was, !was.isEmpty { Text(was).font(.footnote).foregroundStyle(Palette.tertiary).strikethrough() }
            Text(change.text).font(.footnote)
                .foregroundStyle(change.kind == "archived" ? Palette.tertiary : Palette.text)
        }
    }

    /// The same name the notes list gives the file.
    private func noteName(_ file: String, shared: Bool) -> String {
        shared ? "About you" : PersonMemorySheet.noteTitle(file)
    }

    private func verb(_ kind: String) -> String {
        switch kind {
        case "added": "Added"
        case "archived": "Archived"
        case "reviewed": "Reworded"
        case "noted": "Noted"
        case "moved": "Moved"
        case "indexed": "Indexed"
        default: "Changed"
        }
    }
}

/// One memory file: read it, edit and save it, see who changed it when, and go back to an earlier version.
struct HqMemoryFileView: View {
    let store: HqMemoryStore
    let target: HqMemoryTarget
    @Environment(\.dismissModal) private var dismiss
    @State private var file: HqMemoryText?
    @State private var chunks: [KithMemoryChunks.Chunk] = []
    @State private var versions: [HqMemoryVersion] = []
    /// The newest version when the file was opened: a save over a newer one asks first.
    @State private var openedVersion: Int64?
    @State private var loadError: String?
    @State private var editing = false
    @State private var draft = ""
    @State private var warnings: [String] = []
    @State private var diffs: [Int64: String] = [:]
    @State private var diffing: Int64?
    /// A version to go back to; `undo`: the one before the change it undoes.
    @State private var restoring: (version: HqMemoryVersion, undo: HqMemoryVersion?, later: Int)?
    @State private var confirmDiscard = false
    @State private var moved = false
    @State private var confirmDelete = false

    private var dirty: Bool { editing && draft != (file?.text ?? "") }
    private var canEdit: Bool { file.map { !$0.truncated } ?? false }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader(target.name) { actions }
            ScrollViewReader { proxy in
            CardForm {
                if let error = loadError ?? store.writeError {
                    CardSection { Text(error).foregroundStyle(Palette.danger).textSelection(.enabled) }
                }
                if !warnings.isEmpty {
                    CardSection("Notes") {
                        ForEach(warnings, id: \.self) { Text($0).foregroundStyle(Palette.attention) }
                    }
                }
                if let file {
                    content(file)
                    history
                } else if loadError == nil {
                    PageSkeleton(rows: 2)
                }
            }
            // Lazy rows need a moment before they can be scrolled to.
            .task(id: file?.text) {
                guard let line = target.line, !editing, let index = KithMemoryChunks.index(of: line, in: chunks) else { return }
                try? await Task.sleep(for: .milliseconds(150))
                proxy.scrollTo(index, anchor: .top)
            }
            }
        }
        .background(Palette.background)
        // The X asks before discarding unsaved changes; swiping the sheet down is blocked while there are any.
        .environment(\.dismissModal, DismissModalAction { if dirty { confirmDiscard = true } else { dismiss() } })
        .interactiveDismissDisabled(dirty)
        .task { await load() }
        .kithDialog("Discard your changes?", isPresented: $confirmDiscard) {
            [DialogAction("Discard", destructive: true) {
                // Not dirty any more, and closed once the dialog has finished going away.
                editing = false
                Task {
                    try? await Task.sleep(for: .milliseconds(350))
                    dismiss()
                }
            }]
        }
        .kithDialog("Delete \(target.name)?", isPresented: $confirmDelete,
                      message: "The agent stops seeing it. The deletion is kept as a version, so History can bring it back.") {
            [DialogAction("Delete", destructive: true) {
                Task { if await store.delete(shared: target.shared, name: target.name) != nil { dismiss() } }
            }]
        }
        .kithDialog("This file changed since you opened it", isPresented: $moved,
                      message: "The agent or a tidy-up wrote a newer version. Reload to see it (your edit is dropped), or save over it; the newer version stays in History.") {
            [DialogAction("Reload") { Task { await reload() } },
             DialogAction("Save anyway", destructive: true) { Task { await save(force: true) } }]
        }
        .kithDialog(restoring?.undo != nil ? "Undo this change?" : "Restore this version?",
                      isPresented: Binding(get: { restoring != nil }, set: { if !$0 { restoring = nil } }),
                      message: restoring?.undo != nil
                          ? "The file goes back to how it was before this change, as a new entry in History."
                              + ((restoring?.later ?? 0) > 0
                                 ? " This also removes the \(restoring?.later ?? 0) later change\(restoring?.later == 1 ? "" : "s")."
                                 : "")
                          : "The file becomes how it was after this change, as a new entry in History.") {
            [DialogAction(restoring?.undo != nil ? "Undo this change" : "Restore this version") {
                if let pick = restoring { Task { await restore(pick.undo ?? pick.version) } }
            }]
        }
    }

    @ViewBuilder private var actions: some View {
        if store.busy {
            Spinner()
        } else if editing {
            IconButton("Save", systemImage: "checkmark") { Task { await save(force: false) } }
                .disabled(!dirty)
        } else if canEdit {
            HStack(spacing: 2) {
                IconButton("Edit", systemImage: "pencil") {
                    draft = file?.text ?? ""
                    warnings = []
                    withAnimation(Motion.layout) { editing = true }
                }
                // MEMORY.md is the agent's index: the host keeps it.
                if file?.exists == true && !(!target.shared && target.name == "MEMORY.md") {
                    IconButton("Delete", systemImage: "trash") { withAnimation(Motion.layout) { confirmDelete = true } }
                }
            }
        }
    }

    @ViewBuilder private func content(_ file: HqMemoryText) -> some View {
        if editing {
            CardSection(footer: file.exists ? nil : "This file doesn't exist yet. Saving creates it.") {
                TextEditor(text: $draft)
                    .font(.footnote.monospaced())
                    .scrollContentBackground(.hidden)
                    .frame(minHeight: 320)
                    .disabled(store.busy)
            }
        } else {
            CardSection(footer: file.truncated ? "Larger than 512 KB, so only the start is shown and it can't be edited here." : nil) {
                if file.text.isEmpty {
                    Text(file.exists ? "This file is empty." : "This file doesn't exist yet.").foregroundStyle(Palette.secondary)
                } else {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(chunks.enumerated()), id: \.offset) { index, chunk in
                            Text(chunk.text).font(.footnote.monospaced())
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(target.line.flatMap { KithMemoryChunks.index(of: $0, in: chunks) } == index ? Palette.accentDim : .clear)
                                .id(index)
                        }
                    }
                    .textSelection(.enabled)
                }
            }
        }
    }

    // MARK: history

    @ViewBuilder private var history: some View {
        CardSection("History", footer: versions.count <= 1 ? "Changes are recorded from now on." : nil) {
            ForEach(Array(versions.enumerated()), id: \.element.id) { index, version in
                VStack(alignment: .leading, spacing: 6) {
                    HStack(alignment: .top, spacing: 8) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(describe(version))
                            Text("\(Date(milliseconds: version.at).formatted(.relative(presentation: .named))) · \(version.lines) lines\(index == 0 ? " · current" : "")")
                                .font(.caption).foregroundStyle(Palette.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        if index + 1 < versions.count {
                            IconButton(diffs[version.id] == nil ? "Show what changed" : "Hide what changed", systemImage: "plusminus") {
                                Task { await toggleDiff(version, previous: versions[index + 1]) }
                            }
                            .disabled(diffing != nil)
                        }
                        if index > 0 && !editing {
                            IconButton("Restore this version", systemImage: "clock.arrow.circlepath") {
                                restoring = (version, nil, 0)
                            }
                            .disabled(store.busy)
                        }
                        if index + 1 < versions.count && !editing && !version.deleted {
                            IconButton("Undo this change", systemImage: "arrow.uturn.backward") {
                                restoring = (version, versions[index + 1], index)
                            }
                            .disabled(store.busy)
                        }
                    }
                    if let diff = diffs[version.id] { diffView(diff) }
                }
                .padding(.vertical, 4)
            }
        }
    }

    private func diffView(_ diff: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if diff.isEmpty { Text("No difference.").font(.footnote).foregroundStyle(Palette.secondary) }
            ForEach(Array(diff.split(separator: "\n", omittingEmptySubsequences: false).enumerated()), id: \.offset) { _, line in
                Text(String(line))
                    .font(.caption.monospaced())
                    .foregroundStyle(line.hasPrefix("+ ") ? Palette.accent : line.hasPrefix("- ") ? Palette.danger : Palette.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .padding(8)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .textSelection(.enabled)
    }

    private func describe(_ version: HqMemoryVersion) -> String {
        let who = switch version.author {
        case "kai": "You"
        case "agent": "The agent"
        case "tidy": "A tidy-up"
        default: "Another program"
        }
        return switch version.cause {
        case "delete": "\(who) deleted it"
        case "restore": "\(who) restored an earlier version"
        case "undo": "\(who) undid a tidy"
        case "tidy": "\(who) tidied it"
        case "baseline": "First version Kith saw"
        default: "\(who) edited it"
        }
    }

    // MARK: actions

    private func load() async {
        do {
            // History first: the newest version it names can't be newer than the text read after it.
            let past = try await store.history(shared: target.shared, name: target.name)
            let text = try await store.read(shared: target.shared, name: target.name)
            file = text
            chunks = KithMemoryChunks.split(text.text, raw: true)
            versions = past
            openedVersion = past.first?.id
            loadError = nil
            // A file that isn't made yet opens ready to write.
            if !text.exists && !text.truncated && !editing { editing = true }
        } catch {
            loadError = error.localizedDescription
        }
    }

    /// Drops the edit and shows what is on disk now.
    private func reload() async {
        editing = false
        draft = ""
        diffs = [:]
        await load()
    }

    private func save(force: Bool) async {
        guard !store.busy else { return }
        if !force {
            do {
                let latest = try await store.history(shared: target.shared, name: target.name).first?.id
                if latest != openedVersion { moved = true; return }
            } catch {
                loadError = error.localizedDescription
                return
            }
        }
        guard let result = await store.save(shared: target.shared, name: target.name, text: draft) else { return }
        // Warnings never block a save; they are shown after it.
        let note = result.warnings
        withAnimation(Motion.layout) { editing = false }
        await reload()
        warnings = note
    }

    private func restore(_ version: HqMemoryVersion) async {
        guard let result = await store.restore(shared: target.shared, name: target.name, version: version.id) else { return }
        let note = result.warnings
        await reload()
        warnings = note
    }

    private func toggleDiff(_ version: HqMemoryVersion, previous: HqMemoryVersion) async {
        if diffs[version.id] != nil { diffs[version.id] = nil; return }
        diffing = version.id
        defer { diffing = nil }
        do {
            diffs[version.id] = try await store.diff(shared: target.shared, name: target.name, from: previous.id, to: version.id)
        } catch {
            loadError = error.localizedDescription
        }
    }
}
