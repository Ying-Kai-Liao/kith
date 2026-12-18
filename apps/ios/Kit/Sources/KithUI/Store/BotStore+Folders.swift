import KithKit
import Foundation

/// The folder each place works in (see serve/docs/place-folders.md).
extension BotStore {
    static func threadFolderKey(_ botId: String, _ root: String) -> String { "\(botId)/\(root)" }

    /// Where the bot's own chat (`thread == nil`) or one thread works; nil from a host without place folders.
    public func placeFolder(_ botId: String, thread: String? = nil) -> PlaceFolder? {
        guard let thread else { return bots[botId]?.folder }
        return threadFolders[Self.threadFolderKey(botId, thread)]
    }

    /// Re-reads the folder of each thread of `botId` this device has opened.
    func refreshThreadFolders(_ botId: String) {
        let roots = threadFolders.keys.filter { $0.hasPrefix(botId + "/") }.map { String($0.dropFirst(botId.count + 1)) }
        guard !roots.isEmpty else { return }
        Task { for root in roots { await loadThread(botId, root: root) } }
    }

    public func projects(refresh: Bool = false) async throws -> ProjectList {
        let list = try await ready().projects(refresh: refresh)
        if list.error == nil { knownProjects = list.projects }
        return list
    }

    public func recentFolders() async throws -> [RecentFolder] {
        try await ready().recentFolders()
    }

    public func registerProject(id: String, path: String) async throws -> HQProject {
        try await ready().registerProject(id: id, path: path)
    }

    /// Sets (or, with nil, clears) where a place works. A group's lane passes the group as `chat`, `botId` the member.
    /// The host starts the place on a fresh session when its folder changes.
    @discardableResult
    public func setPlaceFolder(_ botId: String, thread: String? = nil, chat: String? = nil, to choice: FolderChoice?) async throws -> PlaceFolder {
        let folder = try await ready().setPlaceFolder(botId: botId, threadId: thread, chat: chat, to: choice)
        if let thread {
            threadFolders[Self.threadFolderKey(botId, thread)] = folder
        } else if chat == nil || chat == botId {
            bots[botId]?.folder = folder
        }
        return folder
    }

    /// The room's project, as the owner sees it in the header chip and Room info, from the group's own `project`. Nil
    /// for a person in the room, who never sees the pick. `inherited` means none is picked (each agent's folder).
    public func roomFolder(_ groupId: String) -> PlaceFolder? {
        guard isOwner, let room = bots[groupId], room.isGroup else { return nil }
        if room.project != nil, knownProjects == nil, !loadingKnownProjects {
            loadingKnownProjects = true
            Task {
                _ = try? await projects()
                loadingKnownProjects = false
            }
        }
        return Self.roomFolder(project: room.project, projects: knownProjects)
    }

    /// None picked is each agent's folder; a project not listed, or with no folder on this computer, is missing.
    /// `projects` nil (not loaded yet) shows the pick plain.
    nonisolated static func roomFolder(project: String?, projects: [HQProject]?) -> PlaceFolder {
        guard let project, !project.isEmpty else { return PlaceFolder(kind: "workspace", name: RoomProjectText.none, inherited: true) }
        let listed = projects?.first { $0.id == project }
        let missing = projects != nil && (listed?.path == nil || listed?.exists != true)
        return PlaceFolder(kind: "project", project: project, path: listed?.path, name: project, missing: missing)
    }

    /// Sets the room's project, or with nil returns every agent in it to its own folder. The host starts each agent's
    /// lane in the room on a fresh session.
    public func setRoomProject(_ groupId: String, project: String?) async throws {
        bots[groupId]?.project = try await ready().setRoomProject(groupId: groupId, project: project)
    }
}
