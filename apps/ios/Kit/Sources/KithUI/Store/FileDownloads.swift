import KithKit
import Foundation
import Observation

protocol FileDownloadWriting: Sendable {
    func save(client: HostClient, entryId: String, file: SharedFile,
              directory: URL, progress: @Sendable (Int64) async -> Void) async throws -> URL
    func remove(_ url: URL) async throws
}

extension FileDownload: FileDownloadWriting {}

@MainActor @Observable
public final class FileDownloads {
    public enum State {
        /// `retry` is false when the host refused for good; trying again would get the same answer.
        case downloading(Int64), saved, failed(String, retry: Bool)
    }
    public struct Export: Identifiable {
        public let id: String
        public let url: URL
        public let botId: String
        public let threadId: String?

        /// The chat presents the sheet unless the file's own thread screen is open, which presents it instead.
        /// A task's replies render inline in the chat, so a thread file is the chat's whenever its thread is closed.
        public func isPresentedByChat(openThread: String?) -> Bool {
            threadId == nil || threadId != openThread
        }
    }
    public private(set) var states: [String: State] = [:]
    public var export: Export?
    @ObservationIgnored private var exported: Export?
    @ObservationIgnored private var tasks: [String: Task<Void, Never>] = [:]
    @ObservationIgnored private let writer: any FileDownloadWriting
    @ObservationIgnored private var retired = false

    public init() { writer = FileDownload() }

    init(writer: any FileDownloadWriting) { self.writer = writer }

    public func save(client: HostClient?, entry: Entry, file: SharedFile) {
        guard !retired else { return }
        guard tasks.isEmpty else {
            if tasks[file.id] == nil { states[file.id] = .failed("Finish the current download first.", retry: true) }
            return
        }
        // This file's export sheet is already waiting in its chat.
        if export?.id == file.id { return }
        // Another file's export whose chat was left never showed its sheet; this tap replaces it.
        dismissExport()
        guard let client else { states[file.id] = .failed("Connect to this computer to download the file.", retry: true); return }
        states[file.id] = .downloading(0)
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("KithDownloads", isDirectory: true)
        tasks[file.id] = Task {
            defer { tasks[file.id] = nil }
            do {
                let url = try await writer.save(client: client, entryId: entry.id, file: file, directory: directory) { [weak self] received in
                    await self?.update(file.id, received: received)
                }
                guard !Task.isCancelled, !retired else { try await writer.remove(url); return }
                states[file.id] = .saved
                let item = Export(id: file.id, url: url, botId: entry.botId, threadId: entry.threadId)
                exported = item
                export = item
            } catch is CancellationError {
                states[file.id] = nil
            } catch {
                if !Task.isCancelled, !retired { states[file.id] = .failed(error.localizedDescription, retry: Self.canRetry(error)) }
            }
        }
    }

    /// A shared picture's bytes, from the cache or read from the computer; nil when they can't be read now.
    public func bytes(client: HostClient?, entry: Entry, file: SharedFile) async -> Data? {
        guard !retired, let client, let reader = writer as? FileDownload, let id = UUID(uuidString: file.id) else { return nil }
        let cache = URL.cachesDirectory.appending(path: "kith-shared").appending(path: id.uuidString)
        return try? await reader.bytes(client: client, entryId: entry.id, file: file, cache: cache)
    }

    private func update(_ id: String, received: Int64) {
        guard !retired, tasks[id]?.isCancelled == false else { return }
        states[id] = .downloading(received)
    }

    /// Whether the same download can work on another try. A lasting refusal is shown as the host's sentence alone.
    static func canRetry(_ error: Error) -> Bool {
        switch error {
        case let host as HostError:
            switch host {
            case .http(let status, _): return status >= 500
            case .upgradeRequired, .unauthorized: return false
            case .unreachable, .computerOffline: return true
            }
        case let file as FileDownloadError:
            // The integrity and truncation errors say to retry, and a retry downloads the bytes again.
            return file != .invalidMetadata
        default: return true
        }
    }

    public func cancel(_ id: String) { tasks[id]?.cancel(); states[id] = nil }

    /// The native share sheet has finished using the verified temporary file.
    public func dismissExport() {
        export = nil
        guard let item = exported else { return }
        exported = nil
        Task { do { try await writer.remove(item.url) } catch { states[item.id] = .failed(error.localizedDescription, retry: true) } }
    }

    public func retire() {
        retired = true
        for task in tasks.values { task.cancel() }
        dismissExport()
        states.removeAll()
    }
}
