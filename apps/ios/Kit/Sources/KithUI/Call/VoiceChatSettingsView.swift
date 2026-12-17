import AVFoundation
import KithKit
import SwiftUI

/// Voice and calls: which voice carries calls (Apple's on this device, Kith's on the computer, or OpenAI /
/// Gemini on the user's own key kept by the computer), the voice and the keys. Opened from a call's gear
/// (a sheet) and from You (pushed); the computer is the `BotStore` in the environment, and the header's menu
/// picks another when the account has two or more.
public struct VoiceChatSettingsView: View {
    var pushed = false
    var back = "You"
    @Environment(BotStore.self) private var store
    @Environment(AccountStore.self) private var accounts
    @State private var chosen: ComputerID?

    public init(pushed: Bool = false, back: String = "You") {
        self.pushed = pushed
        self.back = back
    }

    /// Computers whose keys and voice this person can change: their own, and online to be asked.
    private var choices: [BotStore] {
        accounts.ownedComputers.compactMap { accounts.store(for: $0.id) }.filter { $0.connection == .online || $0.computer.id == store.computer.id }
    }

    private var active: BotStore {
        chosen.flatMap { id in choices.first { $0.computer.id == id } } ?? store
    }

    public var body: some View {
        InnerPage("Voice and calls", root: !pushed, back: back) {
            TileIcon(systemName: "waveform").frame(width: 36, height: 36)
        } context: {
            ComputerContextMenu(hostName: active.hostName, computers: choices.map(\.computer)) { chosen = $0 }
        } content: {
            VoiceChatSettingsBody(store: active)
                .environment(active)
                .id(active.computer.id)
        }
    }
}

/// One computer's voice settings: how a call works, the engine and voice, the model, the keys.
private struct VoiceChatSettingsBody: View {
    @AppStorage(VoiceSettings.engineKey) private var engine = "device"
    @AppStorage(OnDeviceEngine.rateKey) private var rate = Double(AVSpeechUtteranceDefaultSpeechRate)
    @AppStorage(OnDeviceEngine.languageKey) private var language = ""
    @State private var languages = OnDeviceEngine.languageOptions
    @Environment(BotStore.self) private var store
    @State private var keys: [VoiceKeyModel]
    @State private var kith: KithVoiceModel
    @State private var open: ApiKeysRoute?

    init(store: BotStore) {
        _keys = State(initialValue: VoiceProvider.allCases.map { VoiceKeyModel(provider: $0, store: store) })
        _kith = State(initialValue: KithVoiceModel(store: store))
    }

    private enum ApiKeysRoute: Hashable { case list, key(VoiceProvider) }

    private var provider: VoiceProvider? { VoiceProvider(rawValue: engine) }

    var body: some View {
        // One column: the page's own stack spaces its blocks, and `.id` wraps this body as one view.
        VStack(alignment: .leading, spacing: 28) {
            if let provider, let key = keys.first(where: { $0.provider == provider }) {
                ProviderCallSections(provider: provider, key: key, engineRow: engineRow, pauseRow: pauseRow, addKey: { open = .key(provider) }).id(provider)
            } else {
                PageSection("Voice") {
                    PageGrid {
                        engineRow
                        if engine == VoiceSettings.kithEngine {
                            kithVoiceRow
                            languageRow
                        } else {
                            languageRow
                            SettingMenuRow("Reading speed", icon: "speedometer", selection: $rate, options: [
                                (0.42, "Slower"), (Double(AVSpeechUtteranceDefaultSpeechRate), "Normal"), (0.56, "Faster"),
                            ])
                        }
                        pauseRow
                    }
                }
            }
            if engine == VoiceSettings.kithEngine {
                KithVoiceSection(model: kith)
            }
            // No section title: the row's own title says it.
            // With no key the alert above already says so and its button opens the same page.
            if let provider, let key = keys.first(where: { $0.provider == provider }) {
                if key.hasKey {
                    PageGrid {
                        PageRow(title: "\(provider.name) key", subtitle: key.detail, trailing: .chevron, open: { open = .key(provider) }) {
                            TileIcon(systemName: "key")
                        }
                    }
                }
            } else {
                PageGrid {
                    PageRow(title: "API keys", subtitle: VoiceProvider.allCases.map(\.name).joined(separator: ", "), trailing: .chevron,
                            open: { open = .list }) { TileIcon(systemName: "key") }
                }
            }
        }
        .task { for key in keys { await key.load() } }
        .navigationDestination(item: $open) { route in
            switch route {
            case .list: ApiKeysPage(keys: keys)
            case .key(let provider):
                if let key = keys.first(where: { $0.provider == provider }) { ApiKeyPage(key: key, back: "Voice and calls") }
            }
        }
    }

    private var engineRow: SettingMenuRow<String> {
        SettingMenuRow("Engine", icon: "waveform", selection: $engine, options: [
            ("device", "On device"),
            (VoiceSettings.kithEngine, "Kith voice"),
            (VoiceProvider.openAI.rawValue, "OpenAI Realtime"),
            (VoiceProvider.gemini.rawValue, "Gemini Live"),
        ])
    }

    private var languageRow: some View {
        SettingMenuRow("Language", icon: "globe", selection: $language, options: languages)
    }

    private var pauseRow: PauseRow { PauseRow() }

    /// The Kith voice's own voice, once the computer lists some.
    @ViewBuilder private var kithVoiceRow: some View {
        if let status = kith.status, status.available, !status.voices.isEmpty {
            SettingMenuRow("Voice", icon: "mic", selection: Binding(get: { kith.voice }, set: { kith.choose($0) }),
                           options: status.voices.map { ($0, $0) })
        }
    }
}

/// How long a silence ends what you say, before it's sent.
private struct PauseRow: View {
    @AppStorage(OnDeviceEngine.pauseKey) private var pause = 1.5

    var body: some View {
        SettingMenuRow("Send after a pause of", icon: "clock", selection: $pause, options: [(1.0, "1 s"), (1.5, "1.5 s"), (2.5, "2.5 s")])
    }
}

/// Kith voice: the computer's Phonon model (state, download) and the voice. The computer is asked,
/// so an older one shows why it can't.
@MainActor
@Observable
private final class KithVoiceModel {
    let store: BotStore
    var status: LocalVoiceStatus?
    /// Why the voice can't be used, when the computer can't say.
    var problem: String?
    var voice = ""

    init(store: BotStore) { self.store = store }

    var downloading: Bool { status?.state == .downloading }

    func choose(_ next: String) {
        voice = next
        if !next.isEmpty { UserDefaults.standard.set(next, forKey: VoiceSettings.kithVoiceKey) }
    }

    func refresh(prepare: Bool) async {
        guard let client = store.client else {
            problem = "Not connected to \(store.hostName)."
            return
        }
        do {
            let next = prepare ? try await client.voiceLocalPrepare() : try await client.voiceLocalStatus()
            status = next
            problem = nil
            voice = VoiceSettings.kithVoice(in: next) ?? ""
        } catch {
            problem = "\(store.hostName) can't do Kith voice yet. Update Kith there. (\(error.localizedDescription))"
        }
    }
}

/// The Kith voice model, ready, downloading or still to download. No section title: the model is prepared on the Mac.
private struct KithVoiceSection: View {
    let model: KithVoiceModel

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            PageGrid {
                SettingRow("Kith voice model", subtitle: subtitle, icon: "internaldrive") {
                    if let status = model.status, status.available, status.state != .ready, !model.downloading {
                        PagePill(title: status.state == .error ? "Retry" : "Download") { Task { await model.refresh(prepare: true) } }
                    } else {
                        Text(stateText).font(.subheadline).foregroundStyle(Palette.secondary)
                    }
                }
            }
            if let hint { PageErrorLine(hint) }
        }
        .task { await model.refresh(prepare: false) }
        .task(id: model.downloading) {
            // Progress while the model downloads.
            while model.downloading, !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                await model.refresh(prepare: false)
            }
        }
    }

    private var subtitle: String? {
        switch model.status?.state {
        case .downloading: "\(Int((model.status?.progress ?? 0) * 100))%"
        case .ready: nil
        default: model.status?.available == false ? nil : "About 65 MB"
        }
    }

    private var stateText: String {
        switch model.status?.state {
        case .ready: "Ready · 65 MB"
        case .downloading: "Downloading…"
        case .error: "Failed"
        default: model.status?.available == false ? "Unavailable" : "Not downloaded"
        }
    }

    private var hint: String? {
        if let problem = model.problem { return problem }
        guard let status = model.status else { return nil }
        if !status.available { return "Kith voice isn't available on \(model.store.hostName)." }
        return status.state == .error ? (status.error ?? "The voice couldn't be downloaded.") : nil
    }
}

/// One provider's key on the computer: whether it's saved, a test, and the replace and remove that need a place to type.
/// Shared by the key row, its page and the provider's model settings, so each sees the others' changes.
@MainActor
@Observable
private final class VoiceKeyModel {
    let provider: VoiceProvider
    let store: BotStore
    /// nil while the computer hasn't answered yet.
    var saved: Bool?
    var busy = false
    var replacing = false
    var key = ""
    var result: (ok: Bool, text: String)?
    private var testedAt: Date?

    /// Keys are entered on the computer itself (the host takes `setVoiceKey` from loopback only).
    static let canEditKey = false

    init(provider: VoiceProvider, store: BotStore) {
        self.provider = provider
        self.store = store
        let stamp = UserDefaults.standard.double(forKey: testedKey)
        testedAt = stamp > 0 ? Date(timeIntervalSince1970: stamp) : nil
    }

    var hasKey: Bool { saved == true }
    private var testedKey: String { "voiceKeyTested.\(store.computer.id).\(provider.rawValue)" }

    /// "Tested today", or why there's no key.
    var detail: String {
        switch saved {
        case nil: return "Checking…"
        case false: return "Not set"
        case true:
            guard let testedAt else { return "Saved" }
            let when = Calendar.current.isDateInToday(testedAt) ? "today" : "\(RelativeTime.short(testedAt)) ago"
            return "Tested \(when)"
        }
    }

    func load() async {
        guard let client = store.client else {
            saved = false
            result = (false, "Not connected to \(store.hostName).")
            return
        }
        do {
            let status = try await client.voiceStatus()
            VoiceSettings.remember(status)
            saved = status.configured(provider)
        } catch {
            saved = false
            result = (false, error.localizedDescription)
        }
    }

    /// A pasted key is checked with the provider by the computer before it's kept. With a key
    /// saved, Test starts a call credential with the chosen model and voice.
    func test() {
        let typed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !typed.isEmpty || hasKey else { return }
        run { [self] client in
            if typed.isEmpty || !replacing && hasKey {
                let voice = VoiceSettings.voice(provider)
                if UserDefaults.standard.string(forKey: VoiceSettings.modeKey(provider)) == "speech" {
                    _ = try await client.voiceSpeak(provider, model: VoiceSettings.speechModel(provider), voice: voice, text: "OK")
                } else {
                    _ = try await client.voiceSession(provider, model: VoiceSettings.model(provider), voice: voice)
                }
                result = (true, "Key works")
            } else {
                saved = try await client.setVoiceKey(typed, for: provider).configured(provider)
                key = ""
                replacing = false
                result = (true, "Key works and is saved on \(store.hostName)")
            }
            let now = Date()
            testedAt = now
            UserDefaults.standard.set(now.timeIntervalSince1970, forKey: testedKey)
        }
    }

    func remove() {
        run { [self] client in
            saved = try await client.setVoiceKey("", for: provider).configured(provider)
            result = nil
            testedAt = nil
            UserDefaults.standard.removeObject(forKey: testedKey)
        }
    }

    private func run(_ work: @escaping @MainActor (HostClient) async throws -> Void) {
        guard !busy else { return }
        guard let client = store.client else {
            result = (false, "Not connected to \(store.hostName).")
            return
        }
        busy = true
        result = nil
        Task {
            do {
                try await work(client)
            } catch {
                result = (false, error.localizedDescription)
            }
            busy = false
        }
    }
}

/// API keys: one row per provider; a row opens that key's page.
private struct ApiKeysPage: View {
    let keys: [VoiceKeyModel]
    @State private var open: VoiceProvider?

    var body: some View {
        InnerPage("API keys", back: "Voice and calls") {
            TileIcon(systemName: "key").frame(width: 36, height: 36)
        } context: {
            EmptyView()
        } content: {
            PageSection("Providers") {
                PageGrid {
                    ForEach(keys, id: \.provider) { key in
                        PageRow(title: key.provider.name, subtitle: key.detail, trailing: .chevron, open: { open = key.provider }) {
                            TileIcon(systemName: "lock")
                        }
                    }
                }
            }
        }
        .navigationDestination(item: $open) { provider in
            if let key = keys.first(where: { $0.provider == provider }) { ApiKeyPage(key: key, back: "API keys") }
        }
    }
}

/// One key's page: Test, and where the key is replaced or removed.
private struct ApiKeyPage: View {
    @Bindable var key: VoiceKeyModel
    let back: String
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        InnerPage("\(key.provider.name) key", back: back) {
            TileIcon(systemName: "key").frame(width: 36, height: 36)
        } context: {
            PageContextLine(key.store.hostName)
        } content: {
            if key.hasKey && !key.replacing {
                PageSection("Key") {
                    PageGrid {
                        PageRow(title: "Key saved", subtitle: key.detail, trailing: key.busy ? .busy : .pill("Test", action: key.test)) {
                            TileIcon(systemName: "key.fill")
                        }
                        if VoiceKeyModel.canEditKey {
                            PageRow(title: "Replace key", subtitle: "Paste a new one", trailing: .chevron, open: { key.replacing = true; key.result = nil }) {
                                TileIcon(systemName: "pencil")
                            }
                        }
                    }
                }
            } else if VoiceKeyModel.canEditKey {
                PageSection("Key") { keyEntry }
            } else if key.saved == false {
                PageEmptyLine("No \(key.provider.name) key on \(key.store.hostName)",
                              hint: "Add it in Kith on that computer, under Voice and calls.")
            }
            if let result = key.result {
                if result.ok { PageFooter(result.text) } else { PageErrorLine(result.text) }
            }
            if key.hasKey && !key.replacing && VoiceKeyModel.canEditKey {
                PageEndButton("Remove key", role: .destructive,
                              confirm: (title: "Remove the \(key.provider.name) key?", message: "Calls on \(key.provider.name) stop until you add one.", action: "Remove")) {
                    key.remove()
                }
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: key.replacing)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: key.result?.text)
    }

    /// Paste a key; the computer checks it with the provider before keeping it.
    private var keyEntry: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                SecureField("API key", text: $key.key, prompt: Text(key.provider.keyPrompt))
                    .plainTextInput()
                    .textFieldStyle(.plain)
                    .onSubmit(key.test)
                if !key.busy {
                    PagePill(title: "Save", action: key.test)
                        .disabled(key.key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            HStack {
                WebLink("Get a key from \(key.provider.name)", url: key.provider.keyPage).font(.footnote)
                Spacer()
                if key.replacing {
                    Button("Cancel") { key.replacing = false; key.key = ""; key.result = nil }
                        .buttonStyle(.plain)
                        .font(.footnote)
                        .foregroundStyle(Palette.secondary)
                }
            }
        }
    }
}

/// A provider's call mode as two cards, and its rows: the engine, model, voice and this month's minutes.
/// Only usable once its key is saved.
private struct ProviderCallSections: View {
    let provider: VoiceProvider
    let key: VoiceKeyModel
    let engineRow: SettingMenuRow<String>
    let pauseRow: PauseRow
    let addKey: () -> Void
    @Environment(BotStore.self) private var store
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage private var mode: String
    @State private var voice = ""
    @State private var model = ""
    @State private var transcribeModel = ""
    @State private var speechModel = ""
    @State private var models = VoiceModels(models: [], transcribe: [], speech: [])

    init(provider: VoiceProvider, key: VoiceKeyModel, engineRow: SettingMenuRow<String>, pauseRow: PauseRow, addKey: @escaping () -> Void) {
        self.provider = provider
        self.key = key
        self.engineRow = engineRow
        self.pauseRow = pauseRow
        self.addKey = addKey
        _mode = AppStorage(wrappedValue: "realtime", VoiceSettings.modeKey(provider))
    }

    private var speechMode: Bool { mode == "speech" }
    private var hasKey: Bool { key.hasKey }

    var body: some View {
        VStack(alignment: .leading, spacing: 28) {
            if !hasKey {
                PageAlert(title: "No \(provider.name) key", detail: "Calls on \(provider.name) can't start until you add one.",
                          action: .init("Add key", run: addKey))
            }
            PageSection("How a call works") {
                HStack(spacing: 10) {
                    CallModeCard(icon: "waveform", title: "Live", detail: "Talk over replies, like a call", on: !speechMode) { choose("realtime") }
                    CallModeCard(icon: "arrowshape.turn.up.left", title: "Turn by turn", detail: "Sends when you pause, reads replies", on: speechMode) { choose("speech") }
                }
            }
            PageSection("Voice") {
                PageGrid {
                    engineRow
                    if hasKey {
                        if speechMode {
                            SettingMenuRow("Speech to text", icon: "mic", selection: $transcribeModel, options: options($transcribeModel, models.transcribe))
                            SettingMenuRow("Text to speech", icon: "speaker.wave.2", selection: $speechModel, options: options($speechModel, models.speech))
                        } else {
                            SettingMenuRow("Model", icon: "cpu", selection: $model, options: options($model, models.models))
                        }
                        SettingMenuRow("Voice", icon: "mic", selection: $voice, options: provider.voices.map { ($0, $0) })
                    }
                    if speechMode { pauseRow }
                    if hasKey {
                        SettingRow("This month", icon: "calendar") {
                            Text("≈ \(VoiceUsage.minutes(for: provider)) min").font(.subheadline).foregroundStyle(Palette.secondary)
                        }
                    }
                }
            }
        }
        .task(id: hasKey) { await load() }
        .onChange(of: voice) { _, v in UserDefaults.standard.set(v, forKey: VoiceSettings.voiceKey(provider)) }
        .onChange(of: model) { _, m in VoiceSettings.save(m, default: VoiceSettings.defaults(provider).realtime, forKey: VoiceSettings.modelKey(provider)) }
        .onChange(of: transcribeModel) { _, m in
            VoiceSettings.save(m, default: VoiceSettings.defaults(provider).transcribe, forKey: VoiceSettings.transcribeKey(provider))
        }
        .onChange(of: speechModel) { _, m in
            VoiceSettings.save(m, default: VoiceSettings.defaults(provider).speech, forKey: VoiceSettings.speechKey(provider))
        }
    }

    private func choose(_ next: String) {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { mode = next }
    }

    /// The current choice stays listed before the provider's list arrives.
    private func options(_ selection: Binding<String>, _ list: [String]) -> [(String, String)] {
        let all = list.contains(selection.wrappedValue) ? list : [selection.wrappedValue] + list
        return all.map { ($0, $0) }
    }

    private func load() async {
        voice = VoiceSettings.voice(provider)
        model = VoiceSettings.model(provider)
        transcribeModel = VoiceSettings.transcribeModel(provider)
        speechModel = VoiceSettings.speechModel(provider)
        if let data = UserDefaults.standard.data(forKey: VoiceSettings.modelsKey(provider)),
           let cached = try? JSONDecoder().decode(VoiceModels.self, from: data) {
            models = cached
        }
        guard hasKey, let client = store.client, let list = try? await client.voiceModels(provider) else { return }
        models = list
        // A newer default moves every choice the user hasn't made themselves.
        VoiceSettings.remember(list.defaults, for: provider)
        model = VoiceSettings.model(provider)
        transcribeModel = VoiceSettings.transcribeModel(provider)
        speechModel = VoiceSettings.speechModel(provider)
        UserDefaults.standard.set(try? JSONEncoder().encode(list), forKey: VoiceSettings.modelsKey(provider))
    }
}

/// One of the two ways a call can go (page-local, board v5 `.opt2`): a glyph, a name and a line, ringed in ink when chosen.
private struct CallModeCard: View {
    let icon: String
    let title: String
    let detail: String
    let on: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .top) {
                    Image(systemName: icon).font(.system(size: 22, weight: .regular)).foregroundStyle(Palette.text)
                    Spacer(minLength: 0)
                    if on {
                        Image(systemName: "checkmark.circle.fill").font(.system(size: 18)).foregroundStyle(Palette.text)
                    }
                }
                Spacer(minLength: 10)
                Text(title).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
                Text(detail).font(.footnote).foregroundStyle(Palette.secondary).fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 12).padding(.top, 14).padding(.bottom, 13)
            .frame(maxWidth: .infinity, minHeight: 112, alignment: .leading)
            .background(on ? Palette.bubbleAgent : Palette.background, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(on ? Palette.text : Palette.border, lineWidth: 1.5))
            .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        }
        .buttonStyle(PressScale())
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}
