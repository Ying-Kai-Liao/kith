import KithKit
import Foundation
import Observation

/// An hq agent's memory as the host serves it: the files, their history and the tidy-ups.
/// Every call that writes sets `busy`, so a double tap can't send twice.
@MainActor @Observable
final class HqMemoryStore {
    let botId: String
    private let client: () async throws -> HostClient
    var list: HqMemoryList?
    var tidyUps: [HqTidyUp]?
    /// Why the file list couldn't be read (the agent folder is gone, an older host, no connection).
    var listError: String?
    /// Why the tidy-ups couldn't be read; the files stay usable.
    var tidyError: String?
    /// Why the last save, restore or undo failed.
    var writeError: String?
    var busy = false
    /// What the last undo left alone, by tidy-up id.
    var refusals: [Int64: [HqTidyUndo.Refusal]] = [:]
    private var request = 0
    /// Debug demos: the answer is made up, so there is nothing to ask the host.
    private var seeded = false

    init(botId: String, client: @escaping () async throws -> HostClient) {
        self.botId = botId
        self.client = client
    }

    func load() async {
        if seeded { return }
        request += 1
        let asked = request
        let host: HostClient
        do { host = try await client() } catch {
            guard asked == request else { return }
            listError = error.localizedDescription
            return
        }
        do {
            let files = try await host.hqMemoryList(botId: botId)
            guard asked == request else { return }
            list = files
            listError = nil
        } catch {
            guard asked == request else { return }
            listError = error.localizedDescription
        }
        do {
            let runs = try await host.hqTidyUps(botId: botId)
            guard asked == request else { return }
            tidyUps = runs
            tidyError = nil
        } catch {
            guard asked == request else { return }
            tidyError = error.localizedDescription
        }
    }

    func read(shared: Bool, name: String) async throws -> HqMemoryText {
        try await client().hqMemoryRead(botId: botId, shared: shared, name: name)
    }

    func history(shared: Bool, name: String) async throws -> [HqMemoryVersion] {
        try await client().hqMemoryHistory(botId: botId, shared: shared, name: name).versions
    }

    func diff(shared: Bool, name: String, from: Int64?, to: Int64) async throws -> String {
        try await client().hqMemoryDiff(botId: botId, shared: shared, name: name, from: from, to: to).diff
    }

    /// Runs a write; nil when another is pending or it fails (then `error` says why).
    private func write<T>(_ work: (HostClient) async throws -> T) async -> T? {
        guard !busy else { return nil }
        busy = true
        writeError = nil
        defer { busy = false }
        do {
            let value = try await work(try await client())
            await load()
            return value
        } catch {
            self.writeError = error.localizedDescription
            return nil
        }
    }

    func delete(shared: Bool, name: String) async -> HqMemoryWrite? {
        await write { try await $0.hqMemoryDelete(botId: botId, shared: shared, name: name) }
    }

    /// Keeps a fact out of memory for good; false when it failed (`writeError` says why).
    func forget(_ text: String) async -> Bool {
        let fact = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !fact.isEmpty else { return false }
        return await write { try await $0.hqMemoryForget(botId: botId, text: fact) } != nil
    }

    func save(shared: Bool, name: String, text: String) async -> HqMemoryWrite? {
        await write { try await $0.hqMemorySave(botId: botId, shared: shared, name: name, text: text) }
    }

    func restore(shared: Bool, name: String, version: Int64) async -> HqMemoryWrite? {
        await write { try await $0.hqMemoryRestore(botId: botId, shared: shared, name: name, version: version) }
    }

    @discardableResult
    func undoTidy(_ run: HqTidyUp) async -> HqTidyUndo? {
        let result = await write { try await $0.hqUndoTidy(botId: botId, id: run.id) }
        if let result { refusals[run.id] = result.refused }
        return result
    }
}

#if DEBUG
extension HqMemoryStore {
    /// The `agent-memory` and `agent-memory-history` shots: made-up files and tidy-ups, no host.
    static func demo(botId: String) -> HqMemoryStore {
        let store = HqMemoryStore(botId: botId) { throw HqMemoryUnsupported() }
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        store.list = HqMemoryList(
            agent: [HqMemoryFileEntry(name: "MEMORY.md", shared: false, size: 900, modified: now - 3_600_000),
                    HqMemoryFileEntry(name: "repos.md", shared: false, size: 2100, modified: now - 86_400_000),
                    HqMemoryFileEntry(name: "style.md", shared: false, size: 700, modified: now - 4 * 86_400_000)],
            shared: [HqMemoryFileEntry(name: "user.md", shared: true, size: 1400, modified: now - 2 * 86_400_000)])
        let runs: [[String: Any]] = [
            ["id": 2, "at": now - 5 * 3_600_000, "undone": false, "changes": [
                ["kind": "added", "file": "repos.md", "shared": false, "text": "kith uses a rebase-free merge flow"],
                ["kind": "reviewed", "file": "style.md", "shared": false, "text": "Prefer small files", "was": "Prefer short files"]]],
            ["id": 1, "at": now - 3 * 86_400_000, "undone": true, "changes": [
                ["kind": "archived", "file": "MEMORY.md", "shared": false, "text": "Old release checklist"]]],
        ]
        if let data = try? JSONSerialization.data(withJSONObject: ["tidyUps": runs]),
           let decoded = try? JSONDecoder().decode(HqTidyUps.self, from: data) {
            store.tidyUps = decoded.tidyUps
        }
        if let data = try? JSONSerialization.data(withJSONObject: ["file": "repos.md", "reason": "It changed after the tidy."]),
           let refusal = try? JSONDecoder().decode(HqTidyUndo.Refusal.self, from: data) {
            store.refusals[2] = [refusal]
        }
        store.seeded = true
        return store
    }
}
#endif
